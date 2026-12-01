//! All-solutions evaluation. A private execution state isolates bindings and
//! choice points, while copied answer graphs are allocated in the caller.
use super::library::{error, list};
use crate::machine::{
    core::Machine, error_handling::MachineError, instruction::Instruction, term::Term,
    unification::BindingStore,
};
use std::collections::HashMap;
type Result<T> = std::result::Result<T, MachineError>;
impl Machine {
    pub(crate) fn import_term(&mut self, store: &BindingStore, term: &Term) -> Term {
        fn copy(
            m: &mut Machine,
            s: &BindingStore,
            t: &Term,
            vars: &mut HashMap<usize, usize>,
        ) -> Term {
            match t {
                Term::Var(v) => {
                    if let Some(n) = vars.get(v) {
                        return Term::Var(*n);
                    }
                    let n = m.next_var;
                    m.next_var += 1;
                    vars.insert(*v, n);
                    if let Some(t) = s.binding(*v) {
                        let t = copy(m, s, t, vars);
                        m.uf.bind_owned(n, t).unwrap();
                    }
                    Term::Var(n)
                }
                Term::Compound(f, a) => {
                    Term::Compound(f.clone(), a.iter().map(|t| copy(m, s, t, vars)).collect())
                }
                other => other.clone(),
            }
        }
        copy(self, store, term, &mut HashMap::new())
    }
    pub(crate) fn all_solutions(&mut self, name: &str, args: &[Term]) -> Result<()> {
        let template = &args[0];
        let mut goal = self.uf.resolve(&args[1]);
        let mut excluded = self.term_vars(template);
        if name != "findall" {
            loop {
                match &goal {
                    Term::Compound(f, a) if f.as_ref() == "^" && a.len() == 2 => {
                        excluded.extend(self.term_vars(&a[0]));
                        goal = self.uf.resolve(&a[1]);
                    }
                    _ => break,
                }
            }
        }
        let free = if name == "findall" {
            Vec::new()
        } else {
            self.term_vars(&goal)
                .into_iter()
                .filter(|v| !excluded.contains(v))
                .collect::<Vec<_>>()
        };
        let key = Term::compound("$key", free.clone());
        let pair = Term::compound("$answer", vec![key.clone(), template.clone()]);
        let mut child = Machine::new(self.registers.len(), self.code.clone());
        child.predicate_table = self.predicate_table.clone();
        child.builtins = self.builtins.clone();
        child.uf = self.uf.clone();
        child.next_var = self.next_var;
        child.var_base = self.var_base;
        child.meta_templates = self.meta_templates.clone();
        child.prolog_streams = self.prolog_streams.clone();
        child.prolog_flags = self.prolog_flags.clone();
        child.prolog_debug = self.prolog_debug;
        child.prolog_char_conversion = self.prolog_char_conversion.clone();
        child.prolog_operators = self.prolog_operators.clone();
        child.clause_sources = self.clause_sources.clone();
        child.dynamic_predicates = self.dynamic_predicates.clone();
        child.pc = child
            .code
            .iter()
            .position(|i| matches!(i, Instruction::Halt))
            .unwrap_or(child.code.len());
        let initial = child.invoke_prolog(vec![goal]);
        let mut result = initial;
        let mut answers = Vec::new();
        loop {
            if result.is_ok() {
                result = child.run();
            }
            // Database mutations are non-backtrackable, including mutations
            // made before failure or an exception in the collecting goal.
            self.prolog_flags = child.prolog_flags.clone();
            self.prolog_debug = child.prolog_debug;
            self.prolog_char_conversion = child.prolog_char_conversion.clone();
            self.prolog_operators = child.prolog_operators.clone();
            self.code = child.code.clone();
            self.predicate_table = child.predicate_table.clone();
            self.clause_sources = child.clause_sources.clone();
            self.dynamic_predicates = child.dynamic_predicates.clone();
            self.meta_templates = child.meta_templates.clone();
            self.call_gen += 1;
            self.arith_cache.resize_with(self.code.len(), || None);
            self.call_cache.resize_with(self.code.len(), || None);
            match result {
                Ok(()) => answers.push(self.import_term(&child.uf, &pair)),
                Err(e) if e.is_failure() || matches!(e, MachineError::NoChoicePoint) => break,
                Err(MachineError::Exception(ball)) => {
                    let ball = self.import_term(&child.uf, &ball);
                    return Err(MachineError::Exception(ball));
                }
                Err(e) => return Err(e.into_prolog()),
            }
            result = child.execute_fail();
        }
        if name == "findall" {
            let values = answers.into_iter().map(|a| {
                let Term::Compound(_, a) = a else {
                    unreachable!()
                };
                a[1].clone()
            });
            return self.unify(&args[2], &list(values));
        }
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
