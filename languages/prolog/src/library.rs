//! Term operations for the Prolog frontend. Arguments use absolute variable
//! IDs; operations share the VM binding trail and therefore backtrack normally.
use crate::config::ConfigExt;
use crate::database::DatabaseExt;
use crate::machine::{error_handling::MachineError, term::Term};
use crate::runtime::RuntimeExt;
use crate::solutions::SolutionsExt;
use crate::streams::StreamsExt;
use crate::term_io::TermIoExt;
use crate::text::TextExt;
use crate::Machine;
use std::{
    cmp::Ordering,
    collections::{HashMap, HashSet},
};

type Result<T> = std::result::Result<T, MachineError>;
pub(crate) fn supported(name: &str, arity: usize) -> bool {
    #[cfg(feature = "clock")]
    if name == "current_timestamp" && arity == 1 { return true; }
    if name == "shell_enabled" && arity == 0 { return true; }
    #[cfg(all(unix, feature = "shell"))]
    if name == "shell_capture" && arity == 4 { return true; }
    #[cfg(unix)]
    if super::workspace::supported(name, arity) { return true; }
    #[cfg(feature = "json")]
    if super::json::supported(name, arity) { return true; }
    #[cfg(feature = "network")]
    if super::network::supported(name, arity) { return true; }
    if super::streams::helpers::supported(name, arity)
        || super::term_io::supported(name, arity)
        || super::streams::supported(name, arity)
        || super::config::supported(name, arity)
        || super::database::supported(name, arity)
        || super::text::supported(name, arity)
    {
        return true;
    }
    match name {
        "ground" | "acyclic_term" | "once" => arity == 1,
        "=="
        | "\\=="
        | "\\="
        | "@<"
        | "@=<"
        | "@>"
        | "@>="
        | "unify_with_occurs_check"
        | "subsumes_term"
        | "copy_term"
        | "term_variables"
        | "=.."
        | "sort"
        | "keysort" => arity == 2,
        "setup_call_cleanup" | "functor" | "arg" | "compare" | "findall" | "bagof" | "setof" => arity == 3,
        _ => false,
    }
}
pub(crate) fn error(formal: Term) -> MachineError {
    MachineError::Exception(Term::compound("error", vec![formal, Term::str("prolog")]))
}
pub(crate) fn type_error(expected: &str, actual: &Term) -> MachineError {
    error(Term::compound(
        "type_error",
        vec![Term::str(expected), actual.clone()],
    ))
}
pub(crate) fn domain_error(expected: &str, actual: &Term) -> MachineError {
    error(Term::compound(
        "domain_error",
        vec![Term::str(expected), actual.clone()],
    ))
}
pub(crate) fn instantiation() -> MachineError {
    error(Term::str("instantiation_error"))
}
fn failure() -> MachineError {
    MachineError::UnificationFailed(String::new())
}
fn truth(value: bool) -> Result<()> {
    if value {
        Ok(())
    } else {
        Err(failure())
    }
}
pub(crate) fn list(items: impl IntoIterator<Item = Term>) -> Term {
    let items: Vec<_> = items.into_iter().collect();
    items.into_iter().rev().fold(Term::str("[]"), |tail, head| {
        Term::compound(".", vec![head, tail])
    })
}
pub(crate) trait LibraryExt {
    fn prolog_list(&self, term: &Term) -> Result<Vec<Term>>;
    fn term_vars(&self, term: &Term) -> Vec<Term>;
    fn term_acyclic(&self, term: &Term) -> bool;
    fn term_order(&self, a: &Term, b: &Term) -> Ordering;
    fn occurs(&self, variable: usize, term: &Term) -> bool;
    fn checked_unify(&mut self, a: &Term, b: &Term) -> Result<()>;
    fn fresh_term_copy(&mut self, term: &Term) -> Term;
    fn term_library(&mut self, name: &str, args: &[Term]) -> Result<()>;
    fn checked_unify_without_occurs(&mut self, a: &Term, b: &Term) -> Result<()>;
    fn term_functor(&mut self, args: &[Term]) -> Result<()>;
    fn term_univ(&mut self, args: &[Term]) -> Result<()>;
}
impl LibraryExt for Machine {
    fn prolog_list(&self, term: &Term) -> Result<Vec<Term>> {
        let mut result = Vec::new();
        let mut current = term;
        let mut seen = HashSet::new();
        loop {
            match self.uf.resolve_ref(current) {
                Term::Var(_) => return Err(instantiation()),
                Term::Str(s) if s.as_ref() == "[]" => return Ok(result),
                Term::Compound(f, args) if f.as_ref() == "." && args.len() == 2 => {
                    if !seen.insert(args.as_ptr()) {
                        return Err(type_error("list", term));
                    }
                    result.push(args[0].clone());
                    current = &args[1];
                }
                _ => return Err(type_error("list", term)),
            }
        }
    }
    fn term_vars(&self, term: &Term) -> Vec<Term> {
        let mut stack = vec![term];
        let mut seen = HashSet::new();
        let mut vars = HashSet::new();
        let mut result = Vec::new();
        while let Some(t) = stack.pop() {
            match self.uf.resolve_ref(t) {
                Term::Var(v) if vars.insert(*v) => result.push(Term::Var(*v)),
                Term::Compound(_, a) if seen.insert(a.as_ptr()) => stack.extend(a.iter().rev()),
                _ => {}
            }
        }
        result
    }
    fn term_acyclic(&self, term: &Term) -> bool {
        let mut active = HashSet::new();
        let mut done = HashSet::new();
        let mut stack = vec![(term, false)];
        while let Some((t, exit)) = stack.pop() {
            if let Term::Compound(_, args) = self.uf.resolve_ref(t) {
                let key = args.as_ptr();
                if exit {
                    active.remove(&key);
                    done.insert(key);
                    continue;
                }
                if done.contains(&key) {
                    continue;
                }
                if !active.insert(key) {
                    return false;
                }
                stack.push((t, true));
                stack.extend(args.iter().rev().map(|a| (a, false)));
            }
        }
        true
    }
    fn term_order(&self, a: &Term, b: &Term) -> Ordering {
        fn rank(t: &Term) -> u8 {
            match t {
                Term::Var(_) => 0,
                Term::Float(_) => 1,
                Term::Const(_) => 2,
                Term::Str(_) => 3,
                _ => 4,
            }
        }
        let mut stack = vec![(a, b)];
        let mut seen = HashSet::new();
        while let Some((a, b)) = stack.pop() {
            let (a, b) = (self.uf.resolve_ref(a), self.uf.resolve_ref(b));
            let r = rank(a).cmp(&rank(b));
            if !r.is_eq() {
                return r;
            }
            let r = match (a, b) {
                (Term::Var(a), Term::Var(b)) => a.cmp(b),
                (Term::Float(a), Term::Float(b)) => a.value().partial_cmp(&b.value()).unwrap(),
                (Term::Const(a), Term::Const(b)) => a.cmp(b),
                (Term::Str(a), Term::Str(b)) => a.cmp(b),
                (Term::Compound(f, a), Term::Compound(g, b)) => {
                    let r = a.len().cmp(&b.len()).then_with(|| f.cmp(g));
                    if r.is_eq() && seen.insert((a.as_ptr(), b.as_ptr())) {
                        stack.extend(a.iter().zip(b.iter()).rev());
                    }
                    r
                }
                _ => format!("{a:?}").cmp(&format!("{b:?}")),
            };
            if !r.is_eq() {
                return r;
            }
        }
        Ordering::Equal
    }
    fn occurs(&self, variable: usize, term: &Term) -> bool {
        let mut stack = vec![term];
        let mut seen = HashSet::new();
        while let Some(t) = stack.pop() {
            match self.uf.resolve_ref(t) {
                Term::Var(v) if *v == variable => return true,
                Term::Compound(_, a) if seen.insert(a.as_ptr()) => stack.extend(a.iter()),
                _ => {}
            }
        }
        false
    }
    fn checked_unify(&mut self, a: &Term, b: &Term) -> Result<()> {
        let mut stack = vec![(a.clone(), b.clone())];
        let mut seen = HashSet::new();
        while let Some((a, b)) = stack.pop() {
            let (a, b) = (self.uf.resolve(&a), self.uf.resolve(&b));
            match (&a, &b) {
                (Term::Var(a), Term::Var(b)) if a == b => {}
                (Term::Var(v), t) | (t, Term::Var(v)) => {
                    if self.occurs(*v, t) {
                        return Err(failure());
                    }
                    self.uf.bind_owned(*v, t.clone())?;
                }
                (Term::Compound(f, a), Term::Compound(g, b)) if f == g && a.len() == b.len() => {
                    if seen.insert((a.as_ptr(), b.as_ptr())) {
                        stack.extend(a.iter().cloned().zip(b.iter().cloned()).rev());
                    }
                }
                _ if a == b => {}
                _ => return Err(failure()),
            }
        }
        Ok(())
    }
    fn fresh_term_copy(&mut self, term: &Term) -> Term {
        fn copy(m: &mut Machine, t: &Term, vars: &mut HashMap<usize, usize>) -> Term {
            match t {
                Term::Var(v) => {
                    if let Some(n) = vars.get(v) {
                        return Term::Var(*n);
                    }
                    let n = m.next_var;
                    m.next_var += 1;
                    vars.insert(*v, n);
                    if let Some(value) = m.uf.binding(*v).cloned() {
                        let value = copy(m, &value, vars);
                        m.uf.bind_owned(n, value).unwrap();
                    }
                    Term::Var(n)
                }
                Term::Compound(f, a) => {
                    Term::Compound(f.clone(), a.iter().map(|t| copy(m, t, vars)).collect())
                }
                other => other.clone(),
            }
        }
        copy(self, term, &mut HashMap::new())
    }
    fn term_library(&mut self, name: &str, args: &[Term]) -> Result<()> {
        #[cfg(feature = "clock")]
        if name == "current_timestamp" {
            let now = chrono::Local::now().to_rfc3339_opts(chrono::SecondsFormat::Secs, false);
            return self.unify(&args[0], &Term::str(now));
        }
        if name == "shell_enabled" { return truth(cfg!(all(unix, feature = "shell"))); }
        #[cfg(all(unix, feature = "shell"))]
        if name == "shell_capture" { return super::shell::execute(self, args); }
        #[cfg(unix)]
        if super::workspace::supported(name, args.len()) { return super::workspace::execute(self, name, args); }
        #[cfg(feature = "json")]
        if super::json::supported(name, args.len()) { return super::json::execute(self, name, args); }
        #[cfg(feature = "network")]
        if super::network::supported(name, args.len()) { return super::network::execute(self, name, args); }
        if super::streams::helpers::supported(name, args.len()) {
            return super::streams::helpers::execute(self, name, args);
        }
        if name == "setup_call_cleanup" {
            return super::cleanup::start(self, args);
        }
        if name == "once" {
            let call = Term::compound("call", vec![args[0].clone()]);
            return self.invoke_prolog(vec![Term::compound("->", vec![call, Term::str("true")])]);
        }
        if super::term_io::supported(name, args.len()) {
            return self.term_io_library(name, args);
        }
        if super::streams::supported(name, args.len()) {
            return self.stream_library(name, args);
        }
        if super::config::supported(name, args.len()) {
            return self.config_library(name, args);
        }
        if super::database::supported(name, args.len()) {
            return self.database_library(name, args);
        }
        if super::text::supported(name, args.len()) {
            return self.text_library(name, args);
        }
        if matches!(name, "findall" | "bagof" | "setof") {
            return self.all_solutions(name, args);
        }
        let a = self.uf.resolve(&args[0]);
        match name {
            "ground" => truth(self.term_vars(&a).is_empty()),
            "acyclic_term" => truth(self.term_acyclic(&a)),
            "term_variables" => {
                let vars = list(self.term_vars(&a));
                self.unify(&args[1], &vars)
            }
            "copy_term" => {
                let copy = self.fresh_term_copy(&a);
                self.unify(&args[1], &copy)
            }
            "unify_with_occurs_check" => {
                let trail = self.uf.trail.len();
                let result = self.checked_unify(&a, &args[1]);
                if result.is_err() {
                    self.uf.undo_trail(trail);
                }
                result
            }
            "\\=" => {
                let trail = self.uf.trail.len();
                let result = self.checked_unify_without_occurs(&a, &args[1]);
                self.uf.undo_trail(trail);
                truth(result.is_err())
            }
            "subsumes_term" => {
                let vars = self.term_vars(&args[1]);
                let trail = self.uf.trail.len();
                let result = self.checked_unify(&a, &args[1]);
                let unchanged = vars.iter().all(|v| self.uf.resolve_ref(v) == v);
                self.uf.undo_trail(trail);
                truth(result.is_ok() && unchanged)
            }
            "==" | "\\==" | "@<" | "@=<" | "@>" | "@>=" => {
                let o = self.term_order(&a, &args[1]);
                truth(match name {
                    "==" => o.is_eq(),
                    "\\==" => !o.is_eq(),
                    "@<" => o.is_lt(),
                    "@=<" => !o.is_gt(),
                    "@>" => o.is_gt(),
                    _ => !o.is_lt(),
                })
            }
            "compare" => {
                match &a {
                    Term::Var(_) => {}
                    Term::Str(s) if matches!(s.as_ref(), "<" | "=" | ">") => {}
                    Term::Str(_) => return Err(domain_error("order", &a)),
                    _ => return Err(type_error("atom", &a)),
                }
                let o = self.term_order(&args[1], &args[2]);
                self.unify(
                    &a,
                    &Term::str(if o.is_lt() {
                        "<"
                    } else if o.is_gt() {
                        ">"
                    } else {
                        "="
                    }),
                )
            }
            "functor" => self.term_functor(args),
            "arg" => {
                let n = match a {
                    Term::Var(_) => return Err(instantiation()),
                    Term::Const(n) if n >= 0 => n,
                    Term::Const(_) => return Err(domain_error("not_less_than_zero", &a)),
                    _ => return Err(type_error("integer", &a)),
                };
                match self.uf.resolve(&args[1]) {
                    Term::Var(_) => Err(instantiation()),
                    Term::Compound(_, items) => {
                        if n == 0 || n as usize > items.len() {
                            return Err(failure());
                        }
                        self.unify(&args[2], &items[n as usize - 1])
                    }
                    other => Err(type_error("compound", &other)),
                }
            }
            "=.." => self.term_univ(args),
            "sort" | "keysort" => {
                let mut items = self.prolog_list(&a)?;
                if name == "keysort" {
                    for t in &items {
                        let t = self.uf.resolve_ref(t);
                        if !matches!(t,Term::Compound(f,a) if f.as_ref()=="-" && a.len()==2) {
                            return Err(type_error("pair", t));
                        }
                    }
                    items.sort_by(|a, b| {
                        let Term::Compound(_, a) = self.uf.resolve_ref(a) else {
                            unreachable!()
                        };
                        let Term::Compound(_, b) = self.uf.resolve_ref(b) else {
                            unreachable!()
                        };
                        self.term_order(&a[0], &b[0])
                    });
                } else {
                    items.sort_by(|a, b| self.term_order(a, b));
                    items.dedup_by(|a, b| self.term_order(a, b).is_eq());
                }
                self.unify(&args[1], &list(items))
            }
            _ => unreachable!(),
        }
    }
    fn checked_unify_without_occurs(&mut self, a: &Term, b: &Term) -> Result<()> {
        // Ordinary unification may create rational trees. Pair memoization
        // prevents repeated comparison of already visited cyclic structures.
        let mut todo = vec![(a.clone(), b.clone())];
        let mut seen = HashSet::new();
        while let Some((a, b)) = todo.pop() {
            let (a, b) = (self.uf.resolve(&a), self.uf.resolve(&b));
            match (&a, &b) {
                (Term::Var(a), Term::Var(b)) if a == b => {}
                (Term::Var(v), t) | (t, Term::Var(v)) => self.uf.bind_owned(*v, t.clone())?,
                (Term::Compound(f, a), Term::Compound(g, b)) if f == g && a.len() == b.len() => {
                    if seen.insert((a.as_ptr(), b.as_ptr())) {
                        todo.extend(a.iter().cloned().zip(b.iter().cloned()));
                    }
                }
                _ if a == b => {}
                _ => return Err(failure()),
            }
        }
        Ok(())
    }
    fn term_functor(&mut self, args: &[Term]) -> Result<()> {
        let t = self.uf.resolve(&args[0]);
        if !matches!(t, Term::Var(_)) {
            let (name, n) = match t {
                Term::Compound(f, a) => (Term::Str(f), a.len()),
                other => (other, 0),
            };
            self.unify(&args[1], &name)?;
            return self.unify(&args[2], &Term::Const(n as i64));
        }
        let (name, n) = (self.uf.resolve(&args[1]), self.uf.resolve(&args[2]));
        if matches!(name, Term::Var(_)) || matches!(n, Term::Var(_)) {
            return Err(instantiation());
        }
        if !matches!(name, Term::Str(_) | Term::Const(_) | Term::Float(_)) {
            return Err(type_error("atomic", &name));
        }
        let n = match n {
            Term::Const(n) if n >= 0 => n,
            Term::Const(_) => return Err(domain_error("not_less_than_zero", &n)),
            _ => return Err(type_error("integer", &n)),
        };
        if n == 0 {
            return self.unify(&args[0], &name);
        }
        let Term::Str(f) = name else {
            return Err(type_error("atom", &name));
        };
        if n > 65535 {
            return Err(error(Term::compound(
                "representation_error",
                vec![Term::str("max_arity")],
            )));
        }
        let terms = (0..n)
            .map(|_| {
                let v = self.next_var;
                self.next_var += 1;
                Term::Var(v)
            })
            .collect::<Vec<_>>();
        self.unify(&args[0], &Term::Compound(f, terms.into()))
    }
    fn term_univ(&mut self, args: &[Term]) -> Result<()> {
        let t = self.uf.resolve(&args[0]);
        if !matches!(t, Term::Var(_)) {
            let terms = match t {
                Term::Compound(f, a) => {
                    let mut v = vec![Term::Str(f)];
                    v.extend(a.iter().cloned());
                    v
                }
                other => vec![other],
            };
            return self.unify(&args[1], &list(terms));
        }
        let items = self.prolog_list(&args[1])?;
        if items.is_empty() {
            return Err(domain_error("non_empty_list", &self.uf.resolve(&args[1])));
        }
        let head = self.uf.resolve(&items[0]);
        if matches!(head, Term::Var(_)) {
            return Err(instantiation());
        }
        if items.len() == 1 {
            if !matches!(head, Term::Str(_) | Term::Const(_) | Term::Float(_)) {
                return Err(type_error("atomic", &head));
            }
            return self.unify(&args[0], &head);
        }
        let Term::Str(f) = head else {
            return Err(type_error("atom", &head));
        };
        self.unify(&args[0], &Term::Compound(f, items[1..].to_vec().into()))
    }
}
