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

use crate::ast::{Arg, Atom, Expr, Goal, Item, Pred, Program, Question};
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
    if args.is_empty() {
        Term::Atom(key)
    } else {
        Term::Compound(key, args)
    }
}

fn variable(i: usize) -> Term {
    Term::Var(format!("V{i}"))
}

struct Lowering<'a> {
    lexicon: &'a Lexicon,
    surface: &'a dyn Surface,
}

impl Lowering<'_> {
    fn argument(&self, arg: &Arg) -> Term {
        match arg {
            // Store the declared display form so projected entities, quoted
            // text and lowercase symbols have distinct representations.
            Arg::Constant(c) => Term::Atom(self.surface.subject_form(self.lexicon, c)),
            Arg::Var(i) => variable(*i),
            Arg::Integer(n) => Term::Number(*n),
            Arg::Float(n) => Term::Float(*n),
            Arg::Text(s) => Term::Atom(format!("{s:?}")),
            Arg::Symbol(s) => Term::Atom(s.clone()),
            Arg::Compound(f, fields) => Term::Compound(
                f.clone(),
                fields.iter().map(|arg| self.argument(arg)).collect(),
            ),
        }
    }

    fn atom(&self, atom: &Atom) -> Term {
        predicate(
            atom_name(atom),
            atom.args.iter().map(|arg| self.argument(arg)).collect(),
        )
    }

    fn goals(&self, goals: &[Goal]) -> Vec<Term> {
        let mut body = Vec::new();
        for goal in goals {
            match goal {
                Goal::Call(atom) => body.push(self.atom(atom)),
                Goal::RequireNumber(i) => {
                    body.push(Term::Compound("number".into(), vec![variable(*i)]))
                }
                Goal::Compute(i, expr) => {
                    let result = numeric_value(expr, &mut body);
                    body.push(Term::Compound("is".into(), vec![variable(*i), result]));
                }
                Goal::Compare(lhs, op, rhs) => comparison(lhs, op, rhs, &mut body),
            }
        }
        body
    }
}

fn atom_name(atom: &Atom) -> &str {
    match &atom.pred {
        Pred::Kind(key) | Pred::Relation(key) | Pred::Named(key) => key,
    }
}

fn comparison(left: &Expr, op: &str, right: &Expr, body: &mut Vec<Term>) {
    let lhs = numeric_value(left, body);
    let rhs = numeric_value(right, body);
    let symbol = match op {
        "<=" => "=<",
        "=" => "=:=",
        "!=" => "=\\=",
        other => other,
    };
    body.push(Term::Compound(symbol.into(), vec![lhs, rhs]));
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
        Expr::Variable(i) => variable(*i),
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
    let ctx = Lowering { lexicon, surface };
    let mut clauses = Vec::new();
    let mut defined: HashSet<(String, usize)> = HashSet::new();

    for (constant, entry) in lexicon.names_in_order() {
        defined.insert((entry.kind.clone(), 1));
        clauses.push(Clause::Fact {
            head: predicate(
                &entry.kind,
                vec![Term::Atom(surface.subject_form(lexicon, constant))],
            ),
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
                defined.insert((atom_name(atom).to_string(), atom.args.len()));
                clauses.push(Clause::Fact {
                    head: ctx.atom(atom),
                });
            }
            Item::Rule(rule) => {
                defined.insert((atom_name(&rule.head).to_string(), rule.head.args.len()));
                clauses.push(Clause::Rule {
                    head: ctx.atom(&rule.head),
                    body: ctx.goals(&rule.body),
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
                        comparison(left, op, right, &mut body);
                        body.extend([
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
                                ctx.atom(atom),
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
                    Question::Find { goals, columns } => {
                        let mut output = Vec::new();
                        for (i, (label, index)) in columns.iter().enumerate() {
                            if i > 0 {
                                output.push(write_text(", ".into()));
                            }
                            if !label.is_empty() {
                                output.push(write_text(format!("{label} = ")));
                            }
                            output.push(Term::Compound("write".into(), vec![variable(*index)]));
                        }
                        if !columns[0].0.is_empty() {
                            output.push(write_text(".".into()));
                        }
                        enumerate(&mut clauses, &name, ctx.goals(goals), output, refusal);
                    }
                    Question::Which(atom) => {
                        let (prefix, suffix) = surface.which_frame(lexicon, atom);
                        let mut body = Vec::new();
                        let display = if matches!(atom.args[0], Arg::Var(_)) {
                            variable(0)
                        } else {
                            needs_objects = true;
                            let display = Term::Var("S".into());
                            body.push(Term::Compound(
                                "prolang_object".into(),
                                vec![variable(0), display.clone()],
                            ));
                            display
                        };
                        if !prefix.is_empty() {
                            body.push(write_text(prefix));
                        }
                        body.extend([
                            Term::Compound("write".to_string(), vec![display]),
                            write_text(suffix),
                        ]);
                        enumerate(&mut clauses, &name, vec![ctx.atom(atom)], body, refusal);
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
        .chain(
            lexicon
                .signatures
                .iter()
                .map(|(key, types)| (key.clone(), types.len())),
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

    if needs_objects {
        for (constant, _) in lexicon.names_in_order() {
            clauses.push(Clause::Fact {
                head: Term::Compound(
                    "prolang_object".into(),
                    vec![
                        Term::Atom(surface.subject_form(lexicon, constant)),
                        Term::Atom(surface.object_form(lexicon, constant)),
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

// A successful probe commits to listing every proof. Only pure knowledge
// and arithmetic goals participate in the probe, never the output actions.
fn enumerate(
    clauses: &mut Vec<Clause>,
    name: &str,
    goals: Vec<Term>,
    output: Vec<Term>,
    refusal: Vec<Term>,
) {
    let head = Term::Atom(name.to_string());
    let each = Term::Atom(format!("{name}_each"));
    let mut probe = goals.clone();
    probe.extend([Term::Atom("!".into()), each.clone()]);
    clauses.push(Clause::Rule {
        head: head.clone(),
        body: probe,
    });
    clauses.push(Clause::Rule {
        head,
        body: refusal,
    });
    let mut body = goals;
    body.extend(output);
    body.extend([Term::Atom("nl".into()), Term::Atom("fail".into())]);
    clauses.push(Clause::Rule {
        head: each.clone(),
        body,
    });
    clauses.push(Clause::Fact { head: each });
}
