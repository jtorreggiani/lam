//! Bind parameters and validate numeric operations in the grammar's
//! precedence tree. Definitions become visible only after their body.
use super::{error, Node, Scope, Symbols, R};
use crate::ast::{Expr, Item, Type};
use lam_core::machine::{
    arithmetic::{MAX_INTEGER, MIN_INTEGER},
    numeric::Float,
};

fn builtin(name: &str) -> Option<usize> {
    match name {
        "abs" | "sqrt" | "sin" | "cos" | "tan" | "asin" | "acos" | "atan" | "log" | "exp"
        | "round" | "floor" | "ceiling" | "truncate" | "sign" | "float" => Some(1),
        "min" | "max" | "atan2" => Some(2),
        _ => None,
    }
}

fn identifier(node: &Node) -> Result<String, String> {
    let name = node.as_str();
    if matches!(name, "the" | "pi" | "e") || builtin(name).is_some() {
        return Err(error(node, format!("reserved mathematical name '{name}'")));
    }
    Ok(name.into())
}

impl Symbols {
    pub(super) fn formula(&mut self, node: Node) -> Result<Item, String> {
        let mut parts = node.into_inner();
        let id = parts.next().unwrap();
        let name = identifier(&id)?;
        if self.formulas.contains_key(&name) {
            return Err(error(&id, format!("formula '{name}' is already defined")));
        }
        let body = parts.next_back().unwrap();
        let mut params = Vec::new();
        if let Some(list) = parts.next() {
            for node in list.into_inner().filter(|p| p.as_rule() == R::word) {
                let param = identifier(&node)?;
                if params.contains(&param) {
                    return Err(error(&node, format!("duplicate parameter '{param}'")));
                }
                params.push(param);
            }
        }
        let value = self.expression(body, &params, &Scope::default())?;
        let arity = params.len();
        self.formulas.insert(name.clone(), arity);
        Ok(Item::Formula { name, arity, value })
    }

    pub(super) fn expression(
        &self,
        node: Node,
        params: &[String],
        scope: &Scope,
    ) -> Result<Expr, String> {
        let mut parts = node.clone().into_inner();
        match node.as_rule() {
            R::sum | R::product | R::power => {
                let mut value = self.expression(parts.next().unwrap(), params, scope)?;
                while let Some(op) = parts.next() {
                    let rhs = self.expression(parts.next().unwrap(), params, scope)?;
                    let op = if op.as_str() == "%" {
                        "mod"
                    } else {
                        op.as_str()
                    };
                    value = Expr::Operation(op.into(), vec![value, rhs]);
                }
                Ok(value)
            }
            R::unary => {
                let power = parts.next_back().unwrap();
                // The magnitude of the most negative integer cannot be
                // represented as a positive LAM integer.
                let mut signs = parts.rev().peekable();
                let mut value = if signs.peek().is_some_and(|s| s.as_str() == "-")
                    && power.as_str().parse::<u64>() == Ok(MIN_INTEGER.unsigned_abs())
                {
                    signs.next();
                    Expr::Integer(MIN_INTEGER)
                } else {
                    self.expression(power, params, scope)?
                };
                for sign in signs {
                    value = Expr::Operation(sign.as_str().into(), vec![value]);
                }
                Ok(value)
            }
            R::group => self.expression(parts.next().unwrap(), params, scope),
            R::number => {
                let text = node.as_str();
                if text.contains(['.', 'e', 'E']) {
                    Float::parse_literal(text)
                        .map(Expr::Float)
                        .map_err(|e| error(&node, e))
                } else {
                    text.parse::<i64>()
                        .ok()
                        .filter(|n| *n <= MAX_INTEGER)
                        .map(Expr::Integer)
                        .ok_or_else(|| error(&node, "integer literal out of range"))
                }
            }
            R::name => {
                let name = node.as_str();
                let index = *scope
                    .labels
                    .get(name)
                    .ok_or_else(|| error(&node, format!("unbound numeric variable '{name}'")))?;
                if !matches!(scope.types[index], Type::Number) {
                    return Err(error(
                        &node,
                        format!("type error: '{name}' must be numeric"),
                    ));
                }
                Ok(Expr::Variable(index))
            }
            R::symbol => {
                let id = parts.next().unwrap();
                let name = id.as_str();
                let arguments = parts.next();
                if arguments.is_none() {
                    if let Some(i) = params.iter().position(|p| p == name) {
                        return Ok(Expr::Parameter(i));
                    }
                    match name {
                        "pi" => return Ok(Expr::Float(Float::new(std::f64::consts::PI).unwrap())),
                        "e" => return Ok(Expr::Float(Float::new(std::f64::consts::E).unwrap())),
                        _ => {}
                    }
                }
                let function = builtin(name);
                let arity = function
                    .or_else(|| self.formulas.get(name).copied())
                    .ok_or_else(|| error(&id, format!("unknown formula or parameter '{name}'")))?;
                let mut args = Vec::new();
                if let Some(list) = arguments {
                    for arg in list.into_inner().filter(|arg| arg.as_rule() == R::sum) {
                        args.push(self.expression(arg, params, scope)?);
                    }
                }
                if args.len() != arity {
                    return Err(error(
                        &node,
                        format!("'{name}' expects {arity} arguments, got {}", args.len()),
                    ));
                }
                Ok(if function.is_some() {
                    Expr::Operation(name.into(), args)
                } else {
                    Expr::Call(name.into(), args)
                })
            }
            _ => unreachable!(),
        }
    }
}
