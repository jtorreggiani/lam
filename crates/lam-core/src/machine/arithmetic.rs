// src/machine/arithmetic.rs
//! Arithmetic evaluation and expression parsing for the LAM.

use std::fmt;

use crate::term::Term;
use crate::error_handling::MachineError;

/// Integers share the tagged heap's signed 61-bit range in both engines.
pub const MIN_INTEGER: i64 = -(1 << 60);
pub const MAX_INTEGER: i64 = (1 << 60) - 1;

#[inline]
pub fn checked_integer(value: i64) -> Result<i64, MachineError> {
    if (MIN_INTEGER..=MAX_INTEGER).contains(&value) {
        Ok(value)
    } else {
        Err(MachineError::ArithmeticError("Integer overflow (signed 61-bit range)".into()))
    }
}

/// Shared integer semantics. Division truncates toward zero; Prolog `mod`
/// has the divisor's sign. Intermediates use i128 to avoid host overflow.
#[inline]
pub(crate) fn binary(op: &str, a: i64, b: i64) -> Result<i64, MachineError> {
    checked_integer(a)?;
    checked_integer(b)?;
    let (a, b) = (a as i128, b as i128);
    let value = match op {
        "+" => a + b,
        "-" => a - b,
        "*" => a * b,
        "/" | "//" | "mod" if b == 0 => return Err(MachineError::ArithmeticError("Division by zero".into())),
        "/" | "//" => a / b,
        "mod" => {
            let r = a % b;
            if r != 0 && (r < 0) != (b < 0) { r + b } else { r }
        },
        _ => return Err(MachineError::ArithmeticError(format!("Unknown arithmetic functor: {}", op))),
    };
    if value < MIN_INTEGER as i128 || value > MAX_INTEGER as i128 {
        return Err(MachineError::ArithmeticError("Integer overflow (signed 61-bit range)".into()));
    }
    Ok(value as i64)
}

#[inline]
pub(crate) fn negate(a: i64) -> Result<i64, MachineError> {
    binary("-", 0, a)
}

/// Represents an arithmetic expression.
#[derive(Debug, PartialEq, Clone)]
pub enum Expression {
    /// Constant integer.
    Const(i64),
    /// Variable (by register index).
    Var(usize),
    /// Addition.
    Add(Box<Expression>, Box<Expression>),
    /// Subtraction.
    Sub(Box<Expression>, Box<Expression>),
    /// Multiplication.
    Mul(Box<Expression>, Box<Expression>),
    /// Division.
    Div(Box<Expression>, Box<Expression>),
}

/// Evaluates an arithmetic expression using the given registers.
/// Returns the computed integer or a MachineError.
pub fn evaluate(expr: &Expression, registers: &[Option<Term>]) -> Result<i64, MachineError> {
    match expr {
        Expression::Const(n) => checked_integer(*n),
        Expression::Var(idx) => {
            if let Some(Term::Const(val)) = registers.get(*idx).and_then(|opt| opt.as_ref()) {
                checked_integer(*val)
            } else {
                Err(MachineError::UninitializedRegister(*idx))
            }
        },
        Expression::Add(e1, e2) => binary("+", evaluate(e1, registers)?, evaluate(e2, registers)?),
        Expression::Sub(e1, e2) => binary("-", evaluate(e1, registers)?, evaluate(e2, registers)?),
        Expression::Mul(e1, e2) => binary("*", evaluate(e1, registers)?, evaluate(e2, registers)?),
        Expression::Div(e1, e2) => binary("/", evaluate(e1, registers)?, evaluate(e2, registers)?),
    }
}

impl fmt::Display for Expression {
    /// Renders the expression in the infix syntax accepted by `parse_expression`.
    /// Sub-expressions are parenthesized conservatively so precedence survives
    /// a round-trip.
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Expression::Const(n) => write!(f, "{}", n),
            Expression::Var(idx) => write!(f, "R{}", idx),
            Expression::Add(a, b) => write!(f, "({} + {})", a, b),
            Expression::Sub(a, b) => write!(f, "({} - {})", a, b),
            Expression::Mul(a, b) => write!(f, "({} * {})", a, b),
            Expression::Div(a, b) => write!(f, "({} / {})", a, b),
        }
    }
}

/// Parses a string expression into an Expression.
/// The parser supports numbers, parentheses, and the operators +, -, *, and / with standard precedence.
/// Grammar:
///   Expr   → Term { ("+" | "-") Term }
///   Term   → Factor { ("*" | "/") Factor }
///   Factor → number | "(" Expr ")" | "-" Factor
pub fn parse_expression(input: &str) -> Result<Expression, String> {
    let tokens = tokenize(input)?;
    let (expr, pos) = parse_expr(&tokens, 0)?;
    if pos != tokens.len() {
        return Err(format!("Unexpected token at position {}", pos));
    }
    validate_expression(&expr)?;
    Ok(expr)
}

/// Token types for arithmetic parsing.
#[derive(Debug, PartialEq)]
enum Token {
    Number(i64),
    Register(usize),
    Plus,
    Minus,
    Mul,
    Div,
    LParen,
    RParen,
}

/// Tokenizes the input arithmetic expression.
fn tokenize(input: &str) -> Result<Vec<Token>, String> {
    let mut tokens = Vec::new();
    let mut chars = input.chars().peekable();
    while let Some(&ch) = chars.peek() {
        match ch {
            ' ' | '\t' | '\n' => { chars.next(); },
            '+' => { tokens.push(Token::Plus); chars.next(); },
            '-' => { tokens.push(Token::Minus); chars.next(); },
            '*' => { tokens.push(Token::Mul); chars.next(); },
            '/' => { tokens.push(Token::Div); chars.next(); },
            '(' => { tokens.push(Token::LParen); chars.next(); },
            ')' => { tokens.push(Token::RParen); chars.next(); },
            '0'..='9' => {
                let mut num_str = String::new();
                while let Some(&c) = chars.peek() {
                    if c.is_ascii_digit() {
                        num_str.push(c);
                        chars.next();
                    } else {
                        break;
                    }
                }
                let num = num_str.parse::<i64>().map_err(|e| format!("Invalid number: {}", e))?;
                tokens.push(Token::Number(num));
            },
            'R' | 'r' => {
                chars.next();
                let mut num_str = String::new();
                while let Some(&c) = chars.peek() {
                    if c.is_ascii_digit() {
                        num_str.push(c);
                        chars.next();
                    } else {
                        break;
                    }
                }
                if num_str.is_empty() {
                    return Err("Register reference must be followed by a number (e.g. R0)".to_string());
                }
                let reg = num_str.parse::<usize>().map_err(|e| format!("Invalid register: {}", e))?;
                tokens.push(Token::Register(reg));
            },
            _ => return Err(format!("Unexpected character: {}", ch)),
        }
    }
    Ok(tokens)
}

/// Parses an expression: Expr → Term { ("+" | "-") Term }
fn parse_expr(tokens: &[Token], pos: usize) -> Result<(Expression, usize), String> {
    let (mut expr, mut pos) = parse_term(tokens, pos)?;
    while pos < tokens.len() {
        match tokens[pos] {
            Token::Plus => {
                pos += 1;
                let (right, new_pos) = parse_term(tokens, pos)?;
                expr = Expression::Add(Box::new(expr), Box::new(right));
                pos = new_pos;
            },
            Token::Minus => {
                pos += 1;
                let (right, new_pos) = parse_term(tokens, pos)?;
                expr = Expression::Sub(Box::new(expr), Box::new(right));
                pos = new_pos;
            },
            _ => break,
        }
    }
    Ok((expr, pos))
}

/// Parses a term: Term → Factor { ("*" | "/") Factor }
fn parse_term(tokens: &[Token], pos: usize) -> Result<(Expression, usize), String> {
    let (mut term, mut pos) = parse_factor(tokens, pos)?;
    while pos < tokens.len() {
        match tokens[pos] {
            Token::Mul => {
                pos += 1;
                let (right, new_pos) = parse_factor(tokens, pos)?;
                term = Expression::Mul(Box::new(term), Box::new(right));
                pos = new_pos;
            },
            Token::Div => {
                pos += 1;
                let (right, new_pos) = parse_factor(tokens, pos)?;
                term = Expression::Div(Box::new(term), Box::new(right));
                pos = new_pos;
            },
            _ => break,
        }
    }
    Ok((term, pos))
}

/// Parses a factor: Factor → number | "(" Expr ")" | "-" Factor
fn parse_factor(tokens: &[Token], pos: usize) -> Result<(Expression, usize), String> {
    if pos >= tokens.len() {
        return Err("Unexpected end of input".to_string());
    }
    match tokens[pos] {
        Token::Number(n) => Ok((Expression::Const(n), pos + 1)),
        Token::Register(r) => Ok((Expression::Var(r), pos + 1)),
        Token::LParen => {
            let (expr, new_pos) = parse_expr(tokens, pos + 1)?;
            if new_pos >= tokens.len() || tokens[new_pos] != Token::RParen {
                return Err("Missing closing parenthesis".to_string());
            }
            Ok((expr, new_pos + 1))
        },
        Token::Minus => {
            // Handle unary minus as 0 - Factor.
            let (factor, new_pos) = parse_factor(tokens, pos + 1)?;
            let negative = match factor {
                Expression::Const(n) => Expression::Const(n.checked_neg().ok_or("Integer overflow")?),
                other => Expression::Sub(Box::new(Expression::Const(0)), Box::new(other)),
            };
            Ok((negative, new_pos))
        },
        _ => Err(format!("Unexpected token at position {}", pos)),
    }
}

fn validate_expression(expr: &Expression) -> Result<(), String> {
    match expr {
        Expression::Const(n) => { checked_integer(*n).map_err(|e| e.to_string())?; },
        Expression::Var(_) => {},
        Expression::Add(a, b) | Expression::Sub(a, b) | Expression::Mul(a, b) | Expression::Div(a, b) => {
            validate_expression(a)?;
            validate_expression(b)?;
        },
    }
    Ok(())
}
