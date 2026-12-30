//! All-solutions evaluation. A private execution state isolates bindings and
//! choice points, while copied answer graphs are allocated in the caller.
use super::library::{error, list};
use crate::config::ErrorExt;
use crate::library::LibraryExt;
use crate::machine::{
    error_handling::MachineError, instruction::Instruction, term::Term, unification::BindingStore,
};
use crate::runtime::RuntimeExt;
use crate::text::TextExt;
use crate::Machine;
use std::collections::HashMap;
type Result<T> = std::result::Result<T, MachineError>;
pub(crate) trait SolutionsExt {
    fn all_solutions(&mut self, name: &str, args: &[Term]) -> Result<()>;
}
pub(crate) fn import_term(
    dest: &mut BindingStore,
    next: &mut usize,
    source: &BindingStore,
    term: &Term,
) -> Term {
    fn copy(
        dest: &mut BindingStore,
        next: &mut usize,
        source: &BindingStore,
        term: &Term,
        vars: &mut HashMap<usize, usize>,
    ) -> Term {
        match term {
            Term::Var(v) => {
                // Atomic answers have no graph identity. Only variables and
                // structures need the sharing map and destination trail.
                if let scalar @ (Term::Const(_) | Term::Float(_) | Term::Str(_)) =
                    source.resolve_ref(term)
                {
                    return scalar.clone();
                }
                if let Some(n) = vars.get(v) {
                    return Term::Var(*n);
                }
                let n = *next;
                *next += 1;
                vars.insert(*v, n);
                if let Some(t) = source.binding(*v) {
                    let t = copy(dest, next, source, t, vars);
                    dest.bind_owned(n, t).unwrap();
                }
                Term::Var(n)
            }
            Term::Compound(f, a) => Term::Compound(
                f.clone(),
                a.iter()
                    .map(|t| copy(dest, next, source, t, vars))
                    .collect(),
            ),
            other => other.clone(),
        }
    }
    copy(dest, next, source, term, &mut HashMap::new())
}

impl SolutionsExt for Machine {
    fn all_solutions(&mut self, name: &str, args: &[Term]) -> Result<()> {
        let template = &args[0];
        let mut goal = self.uf.resolve(&args[1]);
        let find_all = name == "findall";
        let (key, projection) = if find_all {
            (None, template.clone())
        } else {
            let mut excluded = self.term_vars(template);
            let mut quantifiers = std::collections::HashSet::new();
            while let Term::Compound(f, a) = &goal {
                if f.as_ref() != "^" || a.len() != 2 {
                    break;
                }
                if !quantifiers.insert(a.as_ptr()) {
                    return Err(error(Term::compound(
                        "representation_error",
                        vec![Term::str("cyclic_term")],
                    )));
                }
                excluded.extend(self.term_vars(&a[0]));
                goal = self.uf.resolve(&a[1]);
            }
            let free: Vec<_> = self
                .term_vars(&goal)
                .into_iter()
                .filter(|v| !excluded.contains(v))
                .collect();
            let key = Term::compound("$key", free);
            let pair = Term::compound("$answer", vec![key.clone(), template.clone()]);
            (Some(key), pair)
        };
        let answers = self.with_isolated_search(|child, dest, next| {
            child.pc = child
                .code
                .iter()
                .position(|i| matches!(i, Instruction::Halt))
                .unwrap_or(child.code.len());
            let mut result = child.invoke_prolog(vec![goal]);
            let mut answers = Vec::new();
            loop {
                if result.is_ok() {
                    result = child.run();
                }
                match result {
                    Ok(()) => answers.push(import_term(dest, next, &child.uf, &projection)),
                    Err(e) if e.is_failure() || matches!(e, MachineError::NoChoicePoint) => {
                        return Ok(answers)
                    }
                    Err(MachineError::Exception(ball)) => {
                        let ball = import_term(dest, next, &child.uf, &ball);
                        return Err(MachineError::Exception(ball));
                    }
                    Err(e) => return Err(e.into_prolog()),
                }
                result = child.resume_search();
            }
        })?;
        let Some(key) = key else {
            return self.unify(&args[2], &list(answers.into_iter()));
        };
        fn variant(m: &Machine, t: &Term, vars: &mut HashMap<usize, usize>) -> Term {
            match m.uf.resolve_ref(t) {
                Term::Var(v) => {
                    let n = vars.len();
                    Term::Var(*vars.entry(*v).or_insert(n))
                }
                Term::Compound(f, a) => {
                    Term::Compound(f.clone(), a.iter().map(|t| variant(m, t, vars)).collect())
                }
                other => other.clone(),
            }
        }
        let mut groups: Vec<(Term, Vec<Term>)> = Vec::new();
        let mut index = HashMap::new();
        for answer in answers {
            let Term::Compound(_, a) = answer else {
                unreachable!()
            };
            if !self.term_acyclic(&a[0]) {
                return Err(error(Term::compound(
                    "representation_error",
                    vec![Term::str("cyclic_term")],
                )));
            }
            let normalized = variant(self, &a[0], &mut HashMap::new());
            if let Some(&i) = index.get(&normalized) {
                let (key, values): &mut (Term, Vec<Term>) = &mut groups[i];
                self.unify(key, &a[0])?;
                values.push(a[1].clone());
            } else {
                index.insert(normalized, groups.len());
                groups.push((a[0].clone(), vec![a[1].clone()]));
            }
        }
        groups.sort_by(|(a, _), (b, _)| self.term_order(a, b));
        let mut rows = Vec::new();
        for (group, mut values) in groups {
            if name == "setof" {
                values.sort_by(|a, b| self.term_order(a, b));
                values.dedup_by(|a, b| self.term_order(a, b).is_eq());
            }
            rows.push(vec![(key.clone(), group), (args[2].clone(), list(values))]);
        }
        self.alternatives(rows)
    }
}
