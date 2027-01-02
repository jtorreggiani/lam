//! Resolve ordered goals. Only a positive call or an explicit computation
//! binds a new variable. Comparisons and conclusions consume prior bindings.
use super::{error, Node, Scope, Symbols, R};
use crate::ast::{Arg, Atom, Goal, Item, Pred, Question, Rule, Type};
use lam_core::machine::{arithmetic::checked_integer, numeric::Float};

#[derive(Clone, Copy, PartialEq)]
enum Mode {
    Fact,
    Condition,
    Head,
    Query,
}

impl Mode {
    fn binds(self) -> bool {
        matches!(self, Self::Condition | Self::Query)
    }
}

fn property(node: Node) -> String {
    node.into_inner()
        .map(|part| part.as_str())
        .collect::<Vec<_>>()
        .join(" ")
}

fn relation_key(name: &str) -> String {
    format!("prolang_rel_{name}")
}

fn property_key(name: &str) -> String {
    // Encode each component separately so "unit cost" and "unit_cost" differ.
    format!(
        "prolang_prop_{}",
        name.replace('_', "_u").replace(' ', "_s")
    )
}

impl Symbols {
    fn field_type(&self, node: &Node) -> Result<Type, String> {
        Ok(match node.as_str() {
            "number" => Type::Number,
            "text" => Type::Text,
            "symbol" => Type::Symbol,
            "compound" => Type::Compound,
            "any" => Type::Any,
            _ => Type::Entity(self.kind(node)?),
        })
    }

    pub(super) fn signature(&mut self, node: Node) -> Result<(), String> {
        let mut parts = node.clone().into_inner();
        let first = parts.next().unwrap();
        let (name, key, types) = if node.as_rule() == R::definition {
            let name = first.as_str().to_string();
            let mut names = std::collections::HashSet::new();
            let mut types = Vec::new();
            for field in parts.filter(|p| p.as_rule() == R::field) {
                let mut field = field.into_inner();
                let label = field.next().unwrap();
                if !names.insert(label.as_str()) {
                    return Err(error(&label, "duplicate field name"));
                }
                types.push(match field.next() {
                    Some(t) => self.field_type(&t)?,
                    None => Type::Any,
                });
            }
            let key = relation_key(&name);
            (name, key, types)
        } else {
            let name = property(parts.next().unwrap());
            let types = vec![
                Type::Entity(self.kind(&first)?),
                self.field_type(&parts.next().unwrap())?,
            ];
            let key = property_key(&name);
            (name, key, types)
        };
        if self.lexicon.signatures.insert(key, types).is_some() {
            return Err(error(&node, format!("'{name}' is already defined")));
        }
        Ok(())
    }

    fn signature_for(&self, node: &Node, key: &str, name: &str) -> Result<&[Type], String> {
        self.lexicon
            .signatures
            .get(key)
            .map(Vec::as_slice)
            .ok_or_else(|| error(node, format!("unknown relation or property '{name}'")))
    }

    fn check_value(
        &self,
        node: &Node,
        arg: &Arg,
        expected: &Type,
        scope: &Scope,
    ) -> Result<(), String> {
        let actual = match arg {
            Arg::Constant(key) => Type::Entity(self.lexicon.name(key).unwrap().kind.clone()),
            Arg::Var(i) => scope.types[*i].clone(),
            Arg::Integer(_) | Arg::Float(_) => Type::Number,
            Arg::Text(_) => Type::Text,
            Arg::Symbol(_) => Type::Symbol,
            Arg::Compound(..) => Type::Compound,
        };
        let compatible = match (&actual, expected) {
            (_, Type::Any) => true,
            (Type::Entity(kind), Type::Entity(required)) => self.lexicon.is_subkind(kind, required),
            _ => &actual == expected,
        };
        if compatible {
            Ok(())
        } else {
            Err(error(
                node,
                format!("type error: expected {expected:?}, got {actual:?}"),
            ))
        }
    }

    fn value(
        &self,
        node: Node,
        expected: &Type,
        scope: &mut Scope,
        mode: Mode,
    ) -> Result<Arg, String> {
        let text = node.as_str();
        let arg = match node.as_rule() {
            R::entity => {
                if let Some(&i) = scope.labels.get(text) {
                    // A successful call in a typed position proves the type
                    // of a previously untyped value for subsequent goals.
                    if mode.binds() && scope.types[i] == Type::Any {
                        scope.types[i] = expected.clone();
                    }
                    Arg::Var(i)
                } else if mode.binds()
                    && !text.contains(char::is_whitespace)
                    && self.lexicon.name(&text.to_ascii_lowercase()).is_none()
                {
                    let i = scope.types.len();
                    scope.types.push(expected.clone());
                    scope.labels.insert(text.into(), i);
                    Arg::Var(i)
                } else {
                    self.constant(node.clone())?
                }
            }
            R::signed_number if text.contains(['.', 'e', 'E']) => {
                Arg::Float(Float::parse_literal(text).map_err(|e| error(&node, e))?)
            }
            R::signed_number => Arg::Integer(
                text.parse()
                    .ok()
                    .and_then(|v| checked_integer(v).ok())
                    .ok_or_else(|| error(&node, "integer literal out of range"))?,
            ),
            R::text => Arg::Text(
                text[1..text.len() - 1]
                    .replace("\\\"", "\"")
                    .replace("\\\\", "\\"),
            ),
            R::word => Arg::Symbol(text.into()),
            R::invocation => {
                let mut parts = node.clone().into_inner();
                let name = parts.next().unwrap().as_str().into();
                if parts.len() == 1 {
                    return Err(error(&node, "a compound value requires at least one field"));
                }
                let fields = parts
                    .filter(|p| p.as_rule() != R::close)
                    .map(|p| self.value(p, &Type::Any, scope, mode))
                    .collect::<Result<_, _>>()?;
                Arg::Compound(name, fields)
            }
            _ => unreachable!(),
        };
        self.check_value(&node, &arg, expected, scope)?;
        Ok(arg)
    }

    fn invocation(&self, node: Node, scope: &mut Scope, mode: Mode) -> Result<Atom, String> {
        let mut parts = node.clone().into_inner();
        let name = parts.next().unwrap().as_str();
        let key = relation_key(name);
        let types = self.signature_for(&node, &key, name)?;
        parts.next_back(); // closing parenthesis
        if parts.len() != types.len() {
            return Err(error(
                &node,
                format!(
                    "'{name}' expects {} arguments, got {}",
                    types.len(),
                    parts.len()
                ),
            ));
        }
        let args = parts
            .zip(types)
            .map(|(arg, ty)| self.value(arg, ty, scope, mode))
            .collect::<Result<_, _>>()?;
        Ok(Atom {
            pred: Pred::Named(key),
            args,
        })
    }

    fn argument_for(
        &self,
        node: Node,
        expected: &Type,
        scope: &mut Scope,
        mode: Mode,
    ) -> Result<Arg, String> {
        if node.as_rule() == R::entity
            && (mode == Mode::Query || scope.labels.contains_key(node.as_str()))
        {
            return self.value(node, expected, scope, mode);
        }
        self.argument(node, scope, mode.binds())
    }

    fn atom(&self, node: Node, scope: &mut Scope, mode: Mode) -> Result<Atom, String> {
        if node.as_rule() == R::invocation {
            return self.invocation(node, scope, mode);
        }
        let mut parts = node.into_inner();
        let subject = parts.next().unwrap();
        let pred = parts.next().unwrap();
        let mut args = pred.clone().into_inner();
        let word = args.next().unwrap();
        match pred.as_rule() {
            R::membership => {
                let kind = self.kind(&word)?;
                let arg = if mode == Mode::Query
                    && subject.as_rule() == R::entity
                    && !scope.labels.contains_key(subject.as_str())
                    && self
                        .lexicon
                        .name(&subject.as_str().to_ascii_lowercase())
                        .is_none()
                    && subject.as_str() == subject.clone().into_inner().next().unwrap().as_str()
                {
                    self.value(subject, &Type::Entity(kind.clone()), scope, mode)?
                } else {
                    self.argument(subject, scope, mode.binds())?
                };
                if let Arg::Var(i) = arg {
                    if !matches!(scope.types[i], Type::Entity(_) | Type::Any) {
                        return Err(error(&word, "type error: membership requires an entity"));
                    }
                    if mode.binds()
                        && !matches!(&scope.types[i], Type::Entity(known) if self.lexicon.is_subkind(known, &kind))
                    {
                        scope.types[i] = Type::Entity(kind.clone());
                    }
                }
                Ok(Atom {
                    pred: Pred::Kind(kind),
                    args: vec![arg],
                })
            }
            R::attribute => {
                let name = property(word);
                let key = property_key(&name);
                let types = self.signature_for(&pred, &key, &name)?;
                let owner = if subject.as_rule() == R::entity {
                    self.value(subject, &types[0], scope, mode)?
                } else {
                    self.argument(subject, scope, mode.binds())?
                };
                self.check_value(&pred, &owner, &types[0], scope)?;
                let value = self.value(args.next().unwrap(), &types[1], scope, mode)?;
                Ok(Atom {
                    pred: Pred::Named(key),
                    args: vec![owner, value],
                })
            }
            R::relation => {
                let rel = self
                    .lexicon
                    .relation(word.as_str())
                    .ok_or_else(|| error(&word, format!("unknown relation '{}'", word.as_str())))?;
                let left =
                    self.argument_for(subject, &Type::Entity(rel.from.clone()), scope, mode)?;
                let right = self.argument_for(
                    args.next().unwrap(),
                    &Type::Entity(rel.to.clone()),
                    scope,
                    mode,
                )?;
                self.relation(word, false, left, right, &scope.types)
            }
            _ => unreachable!(),
        }
    }

    fn goals(&self, conditions: Node, scope: &mut Scope, mode: Mode) -> Result<Vec<Goal>, String> {
        let mut goals = Vec::new();
        for node in conditions.into_inner() {
            let mut parts = node.clone().into_inner();
            // An untyped field may hold a data term such as sqrt(4). Do
            // not pass it to the arithmetic evaluator as an expression.
            if matches!(node.as_rule(), R::test | R::binding) {
                for name in parts
                    .clone()
                    .filter(|p| p.as_rule() == R::sum)
                    .flat_map(|p| p.into_inner().flatten())
                    .filter(|p| p.as_rule() == R::name)
                {
                    if let Some(&i) = scope.labels.get(name.as_str()) {
                        if scope.types[i] == Type::Any {
                            goals.push(Goal::RequireNumber(i));
                            scope.types[i] = Type::Number;
                        }
                    }
                }
            }
            match node.as_rule() {
                R::binding => {
                    let name = parts.next().unwrap();
                    let label = name.as_str();
                    if scope.labels.contains_key(label)
                        || self.lexicon.name(&label.to_ascii_lowercase()).is_some()
                    {
                        return Err(error(&name, format!("'{label}' is already bound")));
                    }
                    let expr = self.expression(parts.next().unwrap(), &[], scope)?;
                    let index = scope.types.len();
                    scope.labels.insert(label.into(), index);
                    scope.types.push(Type::Number);
                    goals.push(Goal::Compute(index, expr));
                }
                R::test => goals.push(Goal::Compare(
                    self.expression(parts.next().unwrap(), &[], scope)?,
                    parts.next().unwrap().as_str().into(),
                    self.expression(parts.next().unwrap(), &[], scope)?,
                )),
                _ => {
                    let start = scope.introduced.len();
                    let atom = self.atom(node, scope, mode)?;
                    // A narrower indefinite phrase needs a runtime membership
                    // test at its first binding, before any later goals run.
                    let mut guards = Vec::new();
                    for (kind, i) in &scope.introduced[start..] {
                        let pos = atom
                            .args
                            .iter()
                            .position(|arg| matches!(arg, Arg::Var(id) if id == i))
                            .unwrap();
                        let guaranteed = match &atom.pred {
                            Pred::Kind(k) => k,
                            Pred::Relation(verb) => {
                                let rel = self.lexicon.relation(verb).unwrap();
                                if pos == 0 {
                                    &rel.from
                                } else {
                                    &rel.to
                                }
                            }
                            Pred::Named(key) => match &self.lexicon.signatures[key][pos] {
                                Type::Entity(k) => k,
                                _ => unreachable!(),
                            },
                        };
                        if !self.lexicon.is_subkind(guaranteed, kind) {
                            guards.push(Goal::Call(Atom {
                                pred: Pred::Kind(kind.clone()),
                                args: vec![Arg::Var(*i)],
                            }));
                        }
                    }
                    goals.push(Goal::Call(atom));
                    goals.extend(guards);
                }
            }
        }
        Ok(goals)
    }

    pub(super) fn statement(&self, node: Node) -> Result<Item, String> {
        let mut scope = Scope::default();
        let mut parts = node.clone().into_inner();
        match node.as_rule() {
            R::yes_call => Ok(Item::Question(Question::YesNo(self.invocation(
                parts.next().unwrap(),
                &mut scope,
                Mode::Fact,
            )?))),
            R::call_fact => Ok(Item::Fact(self.invocation(
                parts.next().unwrap(),
                &mut scope,
                Mode::Fact,
            )?)),
            R::property_fact => Ok(Item::Fact(self.atom(node, &mut scope, Mode::Fact)?)),
            R::conditional => {
                let body = self.goals(parts.next().unwrap(), &mut scope, Mode::Condition)?;
                let head = self.atom(parts.next().unwrap(), &mut scope, Mode::Head)?;
                Ok(Item::Rule(Rule { body, head }))
            }
            R::find => {
                let labels = parts.next().unwrap();
                let goals = self.goals(parts.next().unwrap(), &mut scope, Mode::Query)?;
                let mut columns = Vec::new();
                for label in labels.into_inner() {
                    let name = label.as_str();
                    let index = *scope
                        .labels
                        .get(name)
                        .ok_or_else(|| error(&label, format!("unbound projection '{name}'")))?;
                    if columns.iter().any(|(_, i)| *i == index) {
                        return Err(error(&label, format!("duplicate projection '{name}'")));
                    }
                    columns.push((name.into(), index));
                }
                Ok(Item::Question(Question::Find { goals, columns }))
            }
            R::property_question => {
                let name = property(parts.next().unwrap());
                let key = property_key(&name);
                let signature = self.signature_for(&node, &key, &name)?;
                let owner = self.constant(parts.next().unwrap())?;
                self.check_value(&node, &owner, &signature[0], &scope)?;
                Ok(Item::Question(Question::Find {
                    goals: vec![Goal::Call(Atom {
                        pred: Pred::Named(key),
                        args: vec![owner, Arg::Var(0)],
                    })],
                    columns: vec![(String::new(), 0)],
                }))
            }
            _ => unreachable!(),
        }
    }
}
