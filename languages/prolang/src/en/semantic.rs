//! Resolve the grammar's named nodes in source order. Only this pass knows
//! about declarations, variable scope, relation signatures and formulas.
mod math;

use super::parser::{Node, Rule as R};
use crate::ast::{Arg, Atom, Item, Pred, Program, Question, Rule};
use crate::lexicon::Lexicon;
use std::collections::HashMap;

fn error(node: &Node, message: impl std::fmt::Display) -> String {
    format!("line {}: {message}", node.line_col().0)
}

#[derive(Default)]
struct Scope {
    kinds: Vec<String>,
    labels: HashMap<String, usize>,
}

#[derive(Default)]
struct Symbols {
    lexicon: Lexicon,
    formulas: HashMap<String, usize>,
}

pub(super) fn analyze(root: Node) -> Result<(Program, Lexicon), String> {
    let mut symbols = Symbols::default();
    let mut program = Program::default();
    for node in root.into_inner() {
        let mut parts = node.clone().into_inner();
        let item = match node.as_rule() {
            R::EOI => break,
            R::kind_decl => {
                let kind = parts.next().unwrap();
                let parent = parts.next().unwrap();
                symbols
                    .lexicon
                    .define_kind(kind.as_str(), parent.as_str())
                    .map_err(|e| error(&parent, e))?;
                continue;
            }
            R::relation_decl => {
                let from = parts.next().unwrap();
                let verb = parts.next().unwrap();
                let to = parts.next().unwrap();
                symbols
                    .lexicon
                    .define_relation(&format!("{}s", verb.as_str()), from.as_str(), to.as_str())
                    .map_err(|e| error(&to, e))?;
                continue;
            }
            R::name_decl => {
                let entity = parts.next().unwrap();
                let name = entity.clone().into_inner().next().unwrap();
                let kind = parts.next().unwrap();
                symbols
                    .lexicon
                    .define_name(
                        name.as_str(),
                        &symbols.kind(&kind)?,
                        entity.as_str() != name.as_str(),
                    )
                    .map_err(|e| error(&name, e))?;
                continue;
            }
            R::formula => symbols.formula(node)?,
            R::conditional => {
                let mut scope = Scope::default();
                let head = parts.next_back().unwrap();
                let body = parts
                    .map(|atom| symbols.atom(atom, &mut scope, true))
                    .collect::<Result<_, _>>()?;
                let head = symbols.atom(head, &mut scope, false)?;
                Item::Rule(Rule {
                    vars: scope.kinds,
                    body,
                    head,
                })
            }
            R::calculation => Item::Question(Question::Calculate(
                symbols.expression(parts.next().unwrap(), &[])?,
            )),
            R::comparison => Item::Question(Question::Compare {
                left: symbols.expression(parts.next().unwrap(), &[])?,
                op: parts.next().unwrap().as_str().into(),
                right: symbols.expression(parts.next().unwrap(), &[])?,
            }),
            R::yes_kind | R::list_kind => {
                let pred = Pred::Kind(symbols.kind(&parts.next_back().unwrap())?);
                let q = match parts.next() {
                    Some(entity) => Question::YesNo(Atom {
                        pred,
                        args: vec![symbols.constant(entity)?],
                    }),
                    None => Question::Which(Atom {
                        pred,
                        args: vec![Arg::Var(0)],
                    }),
                };
                Item::Question(q)
            }
            R::fact | R::yes_relation | R::list_subjects | R::list_objects => {
                let subject = if node.as_rule() == R::list_subjects {
                    Arg::Var(0)
                } else {
                    symbols.constant(parts.next().unwrap())?
                };
                let verb = parts.next().unwrap();
                let object = match parts.next() {
                    Some(entity) => symbols.constant(entity)?,
                    None => Arg::Var(0),
                };
                let infinitive = matches!(node.as_rule(), R::yes_relation | R::list_objects);
                let atom = symbols.relation(verb, infinitive, subject, object, &[])?;
                match node.as_rule() {
                    R::fact => Item::Fact(atom),
                    R::yes_relation => Item::Question(Question::YesNo(atom)),
                    _ => Item::Question(Question::Which(atom)),
                }
            }
            _ => unreachable!("unexpected statement {:?}", node.as_rule()),
        };
        program.items.push(item);
    }
    Ok((program, symbols.lexicon))
}

impl Symbols {
    fn kind(&self, node: &Node) -> Result<String, String> {
        let kind = node.as_str();
        if !self.lexicon.is_kind(kind) {
            return Err(error(node, format!("unknown kind '{kind}'")));
        }
        Ok(kind.into())
    }

    fn constant(&self, entity: Node) -> Result<Arg, String> {
        let name = entity.into_inner().next().unwrap();
        let key = name.as_str().to_ascii_lowercase();
        if self.lexicon.name(&key).is_none() {
            return Err(error(&name, format!("unknown name '{}'", name.as_str())));
        }
        Ok(Arg::Constant(key))
    }

    fn relation(
        &self,
        node: Node,
        infinitive: bool,
        subject: Arg,
        object: Arg,
        vars: &[String],
    ) -> Result<Atom, String> {
        let word = node.as_str();
        let verb = if infinitive {
            self.lexicon.infinitive(word).ok_or_else(|| {
                error(
                    &node,
                    format!("unknown relation '{word}' (questions use the infinitive)"),
                )
            })?
        } else {
            word
        };
        let relation = self
            .lexicon
            .relation(verb)
            .ok_or_else(|| error(&node, format!("unknown relation '{verb}'")))?;
        for (arg, position, expected) in [
            (&subject, "subject", &relation.from),
            (&object, "object", &relation.to),
        ] {
            let kind = match arg {
                Arg::Constant(c) => &self.lexicon.name(c).unwrap().kind,
                // A query's open position ranges over its signature.
                Arg::Var(_) if vars.is_empty() => continue,
                Arg::Var(i) => &vars[*i],
            };
            if !self.lexicon.is_subkind(kind, expected) {
                return Err(error(
                    &node,
                    format!(
                        "type error: the {position} of '{verb}' must be a {expected}, got a {kind}"
                    ),
                ));
            }
        }
        Ok(Atom {
            pred: Pred::Relation(verb.into()),
            args: vec![subject, object],
        })
    }

    fn atom(&self, node: Node, scope: &mut Scope, introduce: bool) -> Result<Atom, String> {
        let mut parts = node.into_inner();
        let subject = self.argument(parts.next().unwrap(), scope, introduce)?;
        let predicate = parts.next().unwrap();
        let membership = predicate.as_rule() == R::membership;
        let mut args = predicate.into_inner();
        let word = args.next().unwrap();
        if membership {
            return Ok(Atom {
                pred: Pred::Kind(self.kind(&word)?),
                args: vec![subject],
            });
        }
        let object = self.argument(args.next().unwrap(), scope, introduce)?;
        self.relation(word, false, subject, object, &scope.kinds)
    }

    fn argument(&self, node: Node, scope: &mut Scope, introduce: bool) -> Result<Arg, String> {
        let mut parts = node.clone().into_inner();
        match node.as_rule() {
            R::introduction => {
                if !introduce {
                    return Err(error(&node, "cannot introduce a variable in the then-part"));
                }
                let kind = self.kind(&parts.next().unwrap())?;
                let index = scope.kinds.len();
                if let Some(label) = parts.next() {
                    let text = label.as_str();
                    let key = text.to_ascii_lowercase();
                    if self.lexicon.name(&key).is_some()
                        || matches!(key.as_str(), "a" | "an" | "the")
                    {
                        return Err(error(
                            &label,
                            format!("variable label '{text}' conflicts with a name or article"),
                        ));
                    }
                    if scope.labels.insert(text.into(), index).is_some() {
                        return Err(error(&label, format!("duplicate variable label '{text}'")));
                    }
                }
                scope.kinds.push(kind);
                Ok(Arg::Var(index))
            }
            R::reference => {
                let kind = self.kind(&parts.next().unwrap())?;
                let mut matches = scope.kinds.iter().enumerate().filter(|(_, k)| **k == kind);
                let Some((index, _)) = matches.next() else {
                    return Err(error(
                        &node,
                        format!("'the {kind}' does not refer to anything in the if-part"),
                    ));
                };
                if matches.next().is_some() {
                    return Err(error(
                        &node,
                        format!("ambiguous reference 'the {kind}', use a variable label"),
                    ));
                }
                Ok(Arg::Var(index))
            }
            R::entity => match scope.labels.get(node.as_str()) {
                Some(i) => Ok(Arg::Var(*i)),
                None => self.constant(node),
            },
            _ => unreachable!(),
        }
    }
}
