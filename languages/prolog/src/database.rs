//! Dynamic clauses use immutable code addresses and copy-on-write clause
//! lists. Existing calls retain their original list (logical update view).
use super::{
    ast::Term as Ast,
    library::{domain_error, error, instantiation, type_error},
};
use crate::library::LibraryExt;
use crate::machine::{
    core::PredEntry, error_handling::MachineError, instruction::Instruction, term::Term,
};
use crate::text::TextExt;
use crate::Machine;
use std::{collections::HashMap, rc::Rc};
/// Pending clause/2 or retract/1 enumeration over the original clause list.
#[derive(Debug, Clone)]
pub struct DatabaseRetry {
    pub(crate) pattern: Term,
    pub(crate) erase_from: Option<String>,
}

type Result<T> = std::result::Result<T, MachineError>;
pub(crate) fn supported(n: &str, a: usize) -> bool {
    match n {
        "dynamic" | "asserta" | "assertz" | "retract" | "abolish" | "current_predicate"
        | "$erase_clause" => a == 1,
        "clause" => a == 2,
        _ => false,
    }
}
fn indicator(name: &str, arity: usize) -> Term {
    Term::compound("/", vec![Term::str(name), Term::Const(arity as i64)])
}
fn head_key(head: &Term) -> Result<(String, Term)> {
    match head {
        Term::Var(_) => Err(instantiation()),
        Term::Str(n) => Ok((format!("{n}/0"), indicator(n, 0))),
        Term::Compound(n, a) => Ok((format!("{n}/{}", a.len()), indicator(n, a.len()))),
        _ => Err(type_error("callable", head)),
    }
}
fn permission(action: &str, kind: &str, term: Term) -> MachineError {
    error(Term::compound(
        "permission_error",
        vec![Term::str(action), Term::str(kind), term],
    ))
}
pub(crate) trait DatabaseExt {
    fn procedure_indicator(&self, t: &Term) -> Result<(String, Term, usize)>;
    fn validate_declaration(&self, t: &Term) -> Result<()>;
    fn protected_procedure(&self, key: &str) -> bool;
    fn declare_dynamic(&mut self, key: String, pi: Term, arity: usize) -> Result<()>;
    fn source_instance(&mut self, head: &Term, body: &Term) -> Term;
    fn source_ast(&self, t: &Term) -> Result<Ast>;
    fn database_library(&mut self, name: &str, args: &[Term]) -> Result<()>;
    fn scan_clauses(
        &mut self,
        query: Rc<DatabaseRetry>,
        clauses: Rc<Vec<usize>>,
        start: usize,
    ) -> Result<()>;
}
impl DatabaseExt for Machine {
    fn procedure_indicator(&self, t: &Term) -> Result<(String, Term, usize)> {
        let t = self.uf.resolve(t);
        if matches!(t, Term::Var(_)) {
            return Err(instantiation());
        }
        let Term::Compound(f, a) = &t else {
            return Err(type_error("predicate_indicator", &t));
        };
        if f.as_ref() != "/" || a.len() != 2 {
            return Err(type_error("predicate_indicator", &t));
        }
        let (n, k) = (self.uf.resolve(&a[0]), self.uf.resolve(&a[1]));
        if matches!(n, Term::Var(_)) || matches!(k, Term::Var(_)) {
            return Err(instantiation());
        }
        let Term::Str(n) = n else {
            return Err(type_error("atom", &n));
        };
        let arity = match k {
            Term::Const(k) if k >= 0 => k as usize,
            Term::Const(_) => return Err(domain_error("not_less_than_zero", &k)),
            _ => return Err(type_error("integer", &k)),
        };
        if arity > 65535 {
            return Err(error(Term::compound(
                "representation_error",
                vec![Term::str("max_arity")],
            )));
        }
        Ok((format!("{n}/{arity}"), indicator(&n, arity), arity))
    }
    fn validate_declaration(&self, t: &Term) -> Result<()> {
        if let Term::Compound(f, a) = self.uf.resolve_ref(t) {
            if f.as_ref() == "," && a.len() == 2 {
                self.validate_declaration(&a[0])?;
                return self.validate_declaration(&a[1]);
            }
        }
        self.procedure_indicator(t).map(|_| ())
    }
    fn protected_procedure(&self, key: &str) -> bool {
        let Some((n, a)) = key.rsplit_once('/') else {
            return false;
        };
        let a = a.parse().unwrap_or(0);
        super::compiler::call_target(n, a) == n
            || super::library::supported(n, a)
            || (n == "call" && (1..=8).contains(&a))
            || matches!(
                (n, a),
                ("catch", 3)
                    | ("throw", 1)
                    | ("true", 0)
                    | ("fail", 0)
                    | ("!", 0)
                    | ("repeat", 0)
                    | (",", 2)
                    | (";", 2)
                    | ("->", 2)
                    | ("\\+", 1)
            )
    }
    fn declare_dynamic(&mut self, key: String, pi: Term, arity: usize) -> Result<()> {
        if self.protected_procedure(&key) {
            return Err(permission("modify", "static_procedure", pi));
        }
        self.host.dynamic_predicates.insert(key.clone());
        self.predicate_table.entry(key).or_insert(PredEntry {
            clauses: Rc::new(vec![]),
            tags: Rc::new(vec![]),
            width: arity,
        });
        self.invalidate_calls();
        Ok(())
    }
    fn source_instance(&mut self, head: &Term, body: &Term) -> Term {
        fn fresh(m: &mut Machine, t: &Term, vars: &mut HashMap<usize, usize>) -> Term {
            match t {
                Term::Var(v) => {
                    let id = *vars.entry(*v).or_insert_with(|| {
                        let id = m.next_var;
                        m.next_var += 1;
                        id
                    });
                    Term::Var(id)
                }
                Term::Compound(f, a) => {
                    Term::Compound(f.clone(), a.iter().map(|t| fresh(m, t, vars)).collect())
                }
                other => other.clone(),
            }
        }
        fresh(
            self,
            &Term::compound(":-", vec![head.clone(), body.clone()]),
            &mut HashMap::new(),
        )
    }
    fn source_ast(&self, t: &Term) -> Result<Ast> {
        if !self.term_acyclic(t) {
            return Err(type_error("callable", t));
        }
        fn walk(m: &Machine, t: &Term) -> Result<Ast> {
            Ok(match m.uf.resolve_ref(t) {
                Term::Var(v) => Ast::Var(format!("V{v}")),
                Term::Str(s) => Ast::Atom(s.to_string()),
                Term::Const(n) => Ast::Number(*n),
                Term::Float(n) => Ast::Float(*n),
                Term::Compound(f, a) => Ast::Compound(
                    f.to_string(),
                    a.iter().map(|t| walk(m, t)).collect::<Result<_>>()?,
                ),
                t => return Err(type_error("callable", t)),
            })
        }
        walk(self, t)
    }
    fn database_library(&mut self, name: &str, args: &[Term]) -> Result<()> {
        let t = self.uf.resolve(&args[0]);
        match name {
            "dynamic" => {
                if let Term::Compound(f, a) = &t {
                    if f.as_ref() == "," && a.len() == 2 {
                        self.database_library("dynamic", &[a[0].clone()])?;
                        return self.database_library("dynamic", &[a[1].clone()]);
                    }
                }
                let (key, pi, arity) = self.procedure_indicator(&t)?;
                self.declare_dynamic(key, pi, arity)
            }
            "asserta" | "assertz" => {
                let (head, body) = match &t {
                    Term::Compound(f, a) if f.as_ref() == ":-" && a.len() == 2 => {
                        (self.uf.resolve(&a[0]), a[1].clone())
                    }
                    _ => (t.clone(), Term::str("true")),
                };
                let (key, pi) = head_key(&head)?;
                if self.protected_procedure(&key)
                    || (self.predicate_table.contains_key(&key)
                        && !self.host.dynamic_predicates.contains(&key))
                {
                    return Err(permission("modify", "static_procedure", pi));
                }
                let head_ast = self.source_ast(&head)?;
                let body_ast = self.source_ast(&body)?;
                let (_, code, source_head, source_body) =
                    super::compiler::compile_runtime_clause(&head_ast, &body_ast)
                        .map_err(|_| type_error("callable", &body))?;
                self.code.push(Instruction::Halt);
                let address = self.code.len();
                self.code.extend(code);
                self.sync_code();
                self.host.dynamic_predicates.insert(key.clone());
                self.host
                    .clause_sources
                    .insert(address, (source_head, source_body));
                self.register_predicate(key.clone(), address);
                if name == "asserta" {
                    let entry = self.predicate_table.get_mut(&key).unwrap();
                    let clauses = Rc::make_mut(&mut entry.clauses);
                    let last = clauses.pop().unwrap();
                    clauses.insert(0, last);
                    let tags = Rc::make_mut(&mut entry.tags);
                    let last = tags.pop().unwrap();
                    tags.insert(0, last);
                }
                Ok(())
            }
            "abolish" => {
                let (key, pi, _) = self.procedure_indicator(&t)?;
                if self.protected_procedure(&key)
                    || (self.predicate_table.contains_key(&key)
                        && !self.host.dynamic_predicates.contains(&key))
                {
                    return Err(permission("modify", "static_procedure", pi));
                }
                self.predicate_table.remove(&key);
                self.host.dynamic_predicates.remove(&key);
                self.index_table.remove(&key);
                self.invalidate_calls();
                Ok(())
            }
            "$erase_clause" => {
                let Term::Const(addr) = t else {
                    return Err(type_error("integer", &t));
                };
                let key = self
                    .predicate_table
                    .iter()
                    .find(|(_, p)| p.clauses.contains(&(addr as usize)))
                    .map(|(k, _)| k.clone());
                if let Some(key) = key {
                    self.execute_retract_clause(key, addr as usize)?;
                }
                Ok(())
            }
            "current_predicate" => {
                if !matches!(t, Term::Var(_)) {
                    self.procedure_indicator(&t)?;
                }
                let mut keys: Vec<_> = self.predicate_table.keys().cloned().collect();
                keys.sort();
                let mut rows = Vec::new();
                for key in keys {
                    if let Some((n, a)) = key.rsplit_once('/') {
                        if let Ok(a) = a.parse() {
                            rows.push(vec![(args[0].clone(), indicator(n, a))]);
                        }
                    }
                }
                self.alternatives(rows)
            }
            "clause" | "retract" => {
                let (head, body) = if name == "clause" {
                    (t.clone(), args[1].clone())
                } else {
                    match &t {
                        Term::Compound(f, a) if f.as_ref() == ":-" && a.len() == 2 => {
                            (self.uf.resolve(&a[0]), a[1].clone())
                        }
                        _ => (t.clone(), Term::str("true")),
                    }
                };
                let (key, pi) = head_key(&head)?;
                if self.protected_procedure(&key)
                    || (self.predicate_table.contains_key(&key)
                        && !self.host.dynamic_predicates.contains(&key))
                {
                    return Err(permission(
                        if name == "clause" { "access" } else { "modify" },
                        if name == "clause" {
                            "private_procedure"
                        } else {
                            "static_procedure"
                        },
                        pi,
                    ));
                }
                let clauses = self
                    .predicate_table
                    .get(&key)
                    .map(|p| p.clauses.clone())
                    .unwrap_or_default();
                let query = Rc::new(DatabaseRetry {
                    pattern: Term::compound(":-", vec![head, body]),
                    erase_from: (name == "retract").then_some(key),
                });
                self.scan_clauses(query, clauses, 0)
            }
            _ => unreachable!(),
        }
    }

    /// The address list is immutable for this invocation. Only instantiate
    /// clauses as they are visited, including on retry after a database edit.
    fn scan_clauses(
        &mut self,
        query: Rc<DatabaseRetry>,
        clauses: Rc<Vec<usize>>,
        start: usize,
    ) -> Result<()> {
        let trail = self.uf.trail.len();
        let fresh = self.next_var;
        for (i, &address) in clauses.iter().enumerate().skip(start) {
            let Some((head, body)) = self.host.clause_sources.get(&address).cloned() else {
                continue;
            };
            let instance = self.source_instance(&head, &body);
            if let Err(error) = self.unify(&query.pattern, &instance) {
                self.uf.undo_trail(trail);
                self.next_var = fresh;
                if error.is_failure() {
                    continue;
                }
                return Err(error);
            }
            if let Some(key) = &query.erase_from {
                // A nested call may already have removed this address.
                if self
                    .predicate_table
                    .get(key)
                    .is_some_and(|p| p.clauses.contains(&address))
                {
                    self.execute_retract_clause(key.clone(), address)?;
                }
            }
            if i + 1 < clauses.len() {
                // Matching changes only bindings and the fresh-variable
                // counter. Save their entry values for the next candidate.
                self.push_choice_point(clauses.clone(), i + 1, usize::MAX);
                let cp = self.choice_stack.last_mut().unwrap();
                cp.uf_trail_len = trail;
                cp.saved_next_var = fresh;
                cp.host_retry = Some((self.pc, Rc::new(super::host::Retry::Database(query))));
            }
            return Ok(());
        }
        Err(MachineError::UnificationFailed(String::new()))
    }
}
