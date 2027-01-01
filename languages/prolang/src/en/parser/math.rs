//! Arithmetic expressions use precedence climbing. Only the numeric
//! operations below and previously declared formulas are callable.
use super::Parser;
use crate::ast::{Expr, Item, Question};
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

impl Parser {
    pub(super) fn starts_expression(&self) -> bool {
        self.tokens.get(self.pos).is_some_and(|t| {
            t.text != "the"
                && t.text.starts_with(|c: char| {
                    c.is_ascii_lowercase() || c.is_ascii_digit() || "+-(".contains(c)
                })
        })
    }

    fn math_name(&mut self) -> Result<String, String> {
        let name = self.word("a formula or parameter name")?;
        if matches!(name.as_str(), "the" | "pi" | "e") || builtin(&name).is_some() {
            return Err(self.err_prev(&format!("reserved mathematical name '{name}'")));
        }
        Ok(name)
    }

    pub(super) fn formula(&mut self) -> Result<Item, String> {
        self.expect_word("let")?;
        let name = self.math_name()?;
        if self.formulas.contains_key(&name) {
            return Err(self.err_prev(&format!("formula '{name}' is already defined")));
        }
        let mut params = Vec::new();
        if self.eat_word("(") {
            loop {
                let param = self.math_name()?;
                if params.contains(&param) {
                    return Err(self.err_prev(&format!("duplicate parameter '{param}'")));
                }
                params.push(param);
                if !self.eat_word(",") {
                    break;
                }
            }
            self.expect(")")?;
        }
        self.expect("=")?;
        let value = self.expression(&params)?;
        let arity = params.len();
        self.formulas.insert(name.clone(), arity);
        Ok(Item::Formula { name, arity, value })
    }

    pub(super) fn comparison(&mut self) -> Result<Item, String> {
        let left = self.expression(&[])?;
        let op = self.next("a comparison operator")?;
        if !matches!(op.as_str(), "=" | "!=" | "<" | ">" | "<=" | ">=") {
            return Err(self.err_prev(&format!("expected a comparison operator, got '{op}'")));
        }
        let right = self.expression(&[])?;
        Ok(Item::Question(Question::Compare { left, op, right }))
    }

    pub(super) fn expression(&mut self, params: &[String]) -> Result<Expr, String> {
        // Bound recursion in both parsing and lowering (including long
        // left-associative chains, whose parser stack stays shallow).
        let end = self.pos + 256;
        self.parse_expr(params, 0, end)
    }

    fn parse_expr(&mut self, params: &[String], min: u8, end: usize) -> Result<Expr, String> {
        if self.pos >= end {
            return Err(self.err_here("numeric expression too long"));
        }
        let token = self.next("a numeric expression")?;
        let mut left = match token.as_str() {
            "(" => {
                let expr = self.parse_expr(params, 0, end)?;
                self.expect(")")?;
                expr
            }
            "-" if self
                .tokens
                .get(self.pos)
                .is_some_and(|t| t.text.parse::<u64>() == Ok(MIN_INTEGER.unsigned_abs())) =>
            {
                self.pos += 1;
                Expr::Integer(MIN_INTEGER)
            }
            "-" | "+" => Expr::Operation(token, vec![self.parse_expr(params, 3, end)?]),
            "pi" => Expr::Float(Float::new(std::f64::consts::PI).unwrap()),
            "e" => Expr::Float(Float::new(std::f64::consts::E).unwrap()),
            _ if token.starts_with(|c: char| c.is_ascii_digit())
                && token.contains(['.', 'e', 'E']) =>
            {
                Expr::Float(
                    Float::parse_literal(&token).map_err(|e| self.err_prev(&e.to_string()))?,
                )
            }
            _ if token.starts_with(|c: char| c.is_ascii_digit()) => Expr::Integer(
                token
                    .parse::<i64>()
                    .ok()
                    .filter(|n| *n <= MAX_INTEGER)
                    .ok_or_else(|| self.err_prev("integer literal out of range"))?,
            ),
            _ if token.starts_with(|c: char| c.is_ascii_lowercase()) => {
                if let Some(index) = params.iter().position(|p| p == &token) {
                    Expr::Parameter(index)
                } else {
                    self.math_call(token, params, end)?
                }
            }
            _ => {
                return Err(self.err_prev(&format!("expected a numeric expression, got '{token}'")))
            }
        };
        while let Some(next) = self.tokens.get(self.pos) {
            let (precedence, right_min) = match next.text.as_str() {
                "+" | "-" => (1, 2),
                "*" | "/" | "//" | "%" => (2, 3),
                "^" | "**" => (4, 4),
                _ => break,
            };
            if precedence < min {
                break;
            }
            let op = if next.text == "%" {
                "mod".into()
            } else {
                next.text.clone()
            };
            self.pos += 1;
            let right = self.parse_expr(params, right_min, end)?;
            left = Expr::Operation(op, vec![left, right]);
        }
        Ok(left)
    }

    fn math_call(&mut self, name: String, params: &[String], end: usize) -> Result<Expr, String> {
        let function = builtin(&name);
        let arity = function
            .or_else(|| self.formulas.get(&name).copied())
            .ok_or_else(|| self.err_prev(&format!("unknown formula or parameter '{name}'")))?;
        let mut args = Vec::new();
        if self.eat_word("(") {
            if !self.eat_word(")") {
                loop {
                    args.push(self.parse_expr(params, 0, end)?);
                    if !self.eat_word(",") {
                        break;
                    }
                }
                self.expect(")")?;
            }
        }
        if args.len() != arity {
            return Err(self.err_prev(&format!(
                "'{name}' expects {arity} arguments, got {}",
                args.len()
            )));
        }
        Ok(if function.is_some() {
            Expr::Operation(name, args)
        } else {
            Expr::Call(name, args)
        })
    }
}
