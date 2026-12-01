//! Dynamic clauses use immutable code addresses and copy-on-write clause
//! lists. Existing calls retain their original list (logical update view).
use super::{
    ast::Term as Ast,
    library::{domain_error, error, instantiation, type_error},
};
use crate::machine::{
    core::{Machine, PredEntry},
    error_handling::MachineError,
    instruction::Instruction,
    term::Term,
};
use std::{collections::HashMap, rc::Rc};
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
impl Machine {
    pub(crate) fn procedure_indicator(&self, t: &Term) -> Result<(String, Term, usize)> {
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
    pub(crate) fn validate_declaration(&self, t: &Term) -> Result<()> {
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
        self.dynamic_predicates.insert(key.clone());
        self.predicate_table.entry(key).or_insert(PredEntry {
            clauses: Rc::new(vec![]),
            tags: Rc::new(vec![]),
            width: arity,
        });
        self.call_gen += 1;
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
    pub(crate) fn database_library(&mut self, name: &str, args: &[Term]) -> Result<()> {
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
                        && !self.dynamic_predicates.contains(&key))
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
                self.arith_cache.resize_with(self.code.len(), || None);
                self.call_cache.resize_with(self.code.len(), || None);
                self.dynamic_predicates.insert(key.clone());
                self.clause_sources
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
                        && !self.dynamic_predicates.contains(&key))
                {
                    return Err(permission("modify", "static_procedure", pi));
                }
                self.predicate_table.remove(&key);
                self.dynamic_predicates.remove(&key);
                self.index_table.remove(&key);
                self.call_gen += 1;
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
                        && !self.dynamic_predicates.contains(&key))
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
                    .map(|p| p.clauses.as_ref().clone())
                    .unwrap_or_default();
                let mut branches = Vec::new();
                for address in clauses {
                    if let Some((h, b)) = self.clause_sources.get(&address).cloned() {
                        let instance = self.source_instance(&h, &b);
                        let pattern = Term::compound(":-", vec![head.clone(), body.clone()]);
                        let equal = Term::compound("=", vec![pattern, instance]);
                        branches.push(if name == "clause" {
                            equal
                        } else {
                            Term::compound(
                                ",",
                                vec![
                                    equal,
                                    Term::compound(
                                        "$erase_clause",
                                        vec![Term::Const(address as i64)],
                                    ),
                                ],
                            )
                        });
                    }
                }
                let mut goal = Term::str("fail");
                for b in branches.into_iter().rev() {
                    goal = Term::compound(";", vec![b, goal]);
                }
                self.invoke_prolog(vec![goal])
            }
            _ => unreachable!(),
        }
    }
}
