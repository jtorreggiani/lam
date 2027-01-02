//! Lowers the prolang core AST to Prolog AST clauses, which compile
//! through the shared `lam-ir`/`lam-compiler` path. The emitted program
//! is self-contained and answers in the surface language:
//!
//! - every declared name becomes a kind-membership fact,
//! - every declared kind becomes a taxonomy rule `parent(X) :- kind(X)`,
//! - rules guard typed variables whose kind is narrower than the
//!   relation signature,
//! - each question becomes a `prolang_answer_N/0` predicate whose
//!   clauses print the pre-verbalized affirmation, one sentence per
//!   solution (which-questions), or the refusal; `main/0` runs them in
//!   source order.

use crate::ast::{Arg, Atom, Expr, Item, Pred, Program, Question};
use crate::lexicon::{Lexicon, ROOT_KIND};
use crate::surface::Surface;
use lam_prolog::ast::{Clause, Term};
use std::collections::HashSet;

// Preserve existing predicate keys unless the host would dispatch a
// built-in. The lexicon reserves prolang_ for generated symbols.
fn predicate(name: &str, args: Vec<Term>) -> Term {
    let key = if lam_prolog::compiler::is_reserved_compound(name, args.len()) {
        format!("prolang_user_{name}")
    } else {
        name.to_string()
    };
    Term::Compound(key, args)
}

fn atom_term(atom: &Atom) -> Term {
    let name = match &atom.pred {
        Pred::Kind(kind) => kind,
        Pred::Relation(verb) => verb,
    };
    let args = atom
        .args
        .iter()
        .map(|arg| match arg {
            Arg::Constant(c) => Term::Atom(c.clone()),
            Arg::Var(i) => Term::Var(format!("V{i}")),
        })
        .collect();
    predicate(name, args)
}

fn write_text(text: String) -> Term {
    Term::Compound("write".to_string(), vec![Term::Atom(text)])
}

fn parameter(index: usize) -> Term {
    Term::Var(format!("P{index}"))
}

// Evaluate arguments left-to-right. Each operation or formula call
// produces one numeric result in a fresh clause-local variable.
fn numeric_value(expr: &Expr, body: &mut Vec<Term>) -> Term {
    match expr {
        Expr::Integer(n) => Term::Number(*n),
        Expr::Float(n) => Term::Float(*n),
        Expr::Parameter(i) => parameter(*i),
        Expr::Operation(name, operands) | Expr::Call(name, operands) => {
            let mut args: Vec<_> = operands.iter().map(|e| numeric_value(e, body)).collect();
            let result = Term::Var(format!("T{}", body.len()));
            if matches!(expr, Expr::Call(..)) {
                args.push(result.clone());
                body.push(Term::Compound(format!("prolang_math_{name}"), args));
            } else {
                body.push(Term::Compound(
                    "is".into(),
                    vec![result.clone(), Term::Compound(name.clone(), args)],
                ));
            }
            result
        }
    }
}

pub fn lower(program: &Program, lexicon: &Lexicon, surface: &dyn Surface) -> Vec<Clause> {
    let mut clauses = Vec::new();
    let mut defined: HashSet<(String, usize)> = HashSet::new();

    for (constant, entry) in lexicon.names_in_order() {
        defined.insert((entry.kind.clone(), 1));
        clauses.push(Clause::Fact {
            head: predicate(&entry.kind, vec![Term::Atom(constant.to_string())]),
        });
    }

    for (kind, parent) in lexicon.kinds_in_order() {
        defined.insert((parent.to_string(), 1));
        clauses.push(Clause::Rule {
            head: predicate(parent, vec![Term::Var("X".to_string())]),
            body: vec![predicate(kind, vec![Term::Var("X".to_string())])],
        });
    }

    let mut answers = Vec::new();
    let mut needs_subjects = false;
    let mut needs_objects = false;

    for item in &program.items {
        match item {
            Item::Formula { name, arity, value } => {
                let mut args: Vec<_> = (0..*arity).map(parameter).collect();
                let mut body = Vec::new();
                args.push(numeric_value(value, &mut body));
                let head = Term::Compound(format!("prolang_math_{name}"), args);
                clauses.push(if body.is_empty() {
                    Clause::Fact { head }
                } else {
                    Clause::Rule { head, body }
                });
            }
            Item::Fact(atom) => {
                let Pred::Relation(verb) = &atom.pred else {
                    unreachable!("facts are relations");
                };
                defined.insert((verb.clone(), 2));
                clauses.push(Clause::Fact {
                    head: atom_term(atom),
                });
            }
            Item::Rule(rule) => {
                let (head_name, head_arity) = match &rule.head.pred {
                    Pred::Kind(kind) => (kind.clone(), 1),
                    Pred::Relation(verb) => (verb.clone(), 2),
                };
                defined.insert((head_name, head_arity));
                let mut body = Vec::new();
                // Check each variable once, at its first binding. A relation
                // guarantees its signature, but may admit a broader kind.
                let mut seen = vec![false; rule.vars.len()];
                for atom in &rule.body {
                    body.push(atom_term(atom));
                    for (position, arg) in atom.args.iter().enumerate() {
                        let Arg::Var(i) = arg else { continue };
                        if seen[*i] {
                            continue;
                        }
                        seen[*i] = true;
                        let guaranteed = match &atom.pred {
                            Pred::Kind(kind) => kind,
                            Pred::Relation(verb) => {
                                let relation = lexicon.relation(verb).expect("checked relation");
                                if position == 0 {
                                    &relation.from
                                } else {
                                    &relation.to
                                }
                            }
                        };
                        if !lexicon.is_subkind(guaranteed, &rule.vars[*i]) {
                            body.push(predicate(&rule.vars[*i], vec![Term::Var(format!("V{i}"))]));
                        }
                    }
                }
                clauses.push(Clause::Rule {
                    head: atom_term(&rule.head),
                    body,
                });
            }
            Item::Question(question) => {
                let name = format!("prolang_answer_{}", answers.len() + 1);
                let head = || Term::Atom(name.clone());
                let refusal = vec![write_text(surface.refusal()), Term::Atom("nl".to_string())];
                match question {
                    Question::Calculate(expr) => {
                        let mut body = Vec::new();
                        let value = numeric_value(expr, &mut body);
                        body.push(Term::Compound("write".into(), vec![value]));
                        body.push(Term::Atom("nl".into()));
                        clauses.push(Clause::Rule { head: head(), body });
                    }
                    Question::Compare { left, op, right } => {
                        let mut body = Vec::new();
                        let lhs = numeric_value(left, &mut body);
                        let rhs = numeric_value(right, &mut body);
                        let symbol = match op.as_str() {
                            "<=" => "=<",
                            "=" => "=:=",
                            "!=" => "=\\=",
                            other => other,
                        };
                        body.extend([
                            Term::Compound(symbol.into(), vec![lhs, rhs]),
                            Term::Atom("!".into()),
                            write_text(surface.comparison_answer(true)),
                            Term::Atom("nl".into()),
                        ]);
                        clauses.push(Clause::Rule { head: head(), body });
                        clauses.push(Clause::Rule {
                            head: head(),
                            body: vec![
                                write_text(surface.comparison_answer(false)),
                                Term::Atom("nl".into()),
                            ],
                        });
                    }
                    Question::YesNo(atom) => {
                        clauses.push(Clause::Rule {
                            head: head(),
                            body: vec![
                                atom_term(atom),
                                Term::Atom("!".to_string()),
                                write_text(surface.affirmation(lexicon, atom)),
                                Term::Atom("nl".to_string()),
                            ],
                        });
                        clauses.push(Clause::Rule {
                            head: head(),
                            body: refusal,
                        });
                    }
                    Question::Which(atom) => {
                        let lookup = if matches!(atom.args[0], Arg::Var(_)) {
                            needs_subjects = true;
                            "prolang_subject"
                        } else {
                            needs_objects = true;
                            "prolang_object"
                        };
                        let (prefix, suffix) = surface.which_frame(lexicon, atom);
                        let each = format!("{name}_each");
                        let goal = || atom_term(atom);
                        clauses.push(Clause::Rule {
                            head: head(),
                            body: vec![
                                goal(),
                                Term::Atom("!".to_string()),
                                Term::Atom(each.clone()),
                            ],
                        });
                        clauses.push(Clause::Rule {
                            head: head(),
                            body: refusal,
                        });
                        let mut body = vec![
                            goal(),
                            Term::Compound(
                                lookup.to_string(),
                                vec![Term::Var("V0".to_string()), Term::Var("S".to_string())],
                            ),
                        ];
                        if !prefix.is_empty() {
                            body.push(write_text(prefix));
                        }
                        body.extend([
                            Term::Compound("write".to_string(), vec![Term::Var("S".to_string())]),
                            write_text(suffix),
                            Term::Atom("nl".to_string()),
                            Term::Atom("fail".to_string()),
                        ]);
                        clauses.push(Clause::Rule {
                            head: Term::Atom(each.clone()),
                            body,
                        });
                        clauses.push(Clause::Fact {
                            head: Term::Atom(each),
                        });
                    }
                }
                answers.push(name);
            }
        }
    }

    // Declared-but-empty predicates must still exist, or querying them
    // raises an existence error instead of failing into the refusal.
    let kinds = std::iter::once(ROOT_KIND).chain(lexicon.kinds_in_order().map(|(k, _)| k));
    let empties: Vec<(String, usize)> = kinds
        .map(|kind| (kind.to_string(), 1))
        .chain(
            lexicon
                .relations_in_order()
                .map(|(verb, _)| (verb.to_string(), 2)),
        )
        .filter(|key| !defined.contains(key))
        .collect();
    for (name, arity) in empties {
        let args = (0..arity).map(|i| Term::Var(format!("V{i}"))).collect();
        clauses.push(Clause::Rule {
            head: predicate(&name, args),
            body: vec![Term::Atom("fail".to_string())],
        });
    }

    for (needed, predicate, subject) in [
        (needs_subjects, "prolang_subject", true),
        (needs_objects, "prolang_object", false),
    ] {
        if !needed {
            continue;
        }
        for (constant, _) in lexicon.names_in_order() {
            clauses.push(Clause::Fact {
                head: Term::Compound(
                    predicate.to_string(),
                    vec![
                        Term::Atom(constant.to_string()),
                        Term::Atom(if subject {
                            surface.subject_form(lexicon, constant)
                        } else {
                            surface.object_form(lexicon, constant)
                        }),
                    ],
                ),
            });
        }
    }

    if !answers.is_empty() {
        clauses.push(Clause::Rule {
            head: Term::Atom("main".to_string()),
            body: answers.into_iter().map(Term::Atom).collect(),
        });
    }

    clauses
}
