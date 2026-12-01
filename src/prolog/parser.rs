// src/prolog/parser.rs
//! A tokenizer-based parser for a basic but standard subset of Prolog.
//!
//! Supported syntax:
//! - Facts and rules (`head :- goal, goal.`)
//! - Directives / queries (`?- goal, goal.`)
//! - Compound terms with arbitrary nesting
//! - Lists: `[]`, `[a, b, c]`, `[H|T]` (desugared to `'.'/2` chains with the
//!   empty list atom `[]`)
//! - Integers and finite decimal/exponent floats (including negative)
//! - Single-quoted atoms (`'Hello world'`)
//! - Operators (by priority): `is`, `=`, `<`, `>`, `=<`, `>=`, `=:=`, `=\=`
//!   below `+`, `-` below `*`, `/`, `//`, `div`, `mod`, `rem` — all parsed into compound terms
//! - Conjunction, disjunction (`;`), if-then (`->`), and negation (`\\+`)
//! - Cut (`!`), parsed as the atom `!`
//! - Comments: `%` to end of line and `/* ... */` (outside quotes)
//!
//! Clauses are separated by top-level periods; the program must end with one.

use crate::prolog::ast::{Clause, Term};

/// Errors that can occur during parsing.
#[derive(Debug)]
pub enum ParseError {
    /// An expected token was missing or the syntax was incorrect.
    UnexpectedToken(String),
    /// The input was empty.
    IncompleteInput,
}

// ---------------------------------------------------------------------------
// Tokenizer
// ---------------------------------------------------------------------------

#[derive(Debug, Clone, PartialEq)]
enum Token {
    Atom(String),
    Var(String),
    Int(i64),
    Float(crate::machine::numeric::Float),
    LParen,
    RParen,
    LBracket,
    RBracket,
    Comma,
    Bar,
    /// `:-`, `?-`, `is`, `=`, `<`, `>`, `=<`, `>=`, `=:=`, `=\=`, `+`, `-`,
    /// `*`, `/`, `mod`
    Op(String),
}

fn tokenize(input: &str) -> Result<Vec<Token>, ParseError> {
    let chars: Vec<char> = input.chars().collect();
    let mut tokens = Vec::new();
    let mut i = 0;
    let n = chars.len();

    // Multi-character symbolic operators, longest first.
    const SYMBOLIC_OPS: [&str; 11] = ["\\+", ":-", "?-", "=:=", "=\\=", "=<", ">=", "=", "<", ">", "|"];

    while i < n {
        let c = chars[i];
        if c.is_whitespace() {
            i += 1;
            continue;
        }
        match c {
            '(' => { tokens.push(Token::LParen); i += 1; },
            ')' => { tokens.push(Token::RParen); i += 1; },
            '[' => { tokens.push(Token::LBracket); i += 1; },
            ']' => { tokens.push(Token::RBracket); i += 1; },
            ',' => { tokens.push(Token::Comma); i += 1; },
            '!' => { tokens.push(Token::Atom("!".to_string())); i += 1; },
             '+' | '*' => { tokens.push(Token::Op(c.to_string())); i += 1; },
            '/' => {
                if chars.get(i+1) == Some(&'/') { tokens.push(Token::Op("//".into())); i += 2; }
                else { tokens.push(Token::Op("/".into())); i += 1; }
            },
            ';' => { tokens.push(Token::Op(";".into())); i += 1; },
            '-' => {
                if chars.get(i+1) == Some(&'>') { tokens.push(Token::Op("->".into())); i += 2; }
                else { tokens.push(Token::Op("-".into())); i += 1; }
            },
            '\'' => {
                // Quoted atom.
                let mut value = String::new();
                i += 1;
                while i < n && chars[i] != '\'' {
                    value.push(chars[i]);
                    i += 1;
                }
                if i >= n {
                    return Err(ParseError::UnexpectedToken("Unterminated quoted atom".to_string()));
                }
                i += 1; // closing quote
                tokens.push(Token::Atom(value));
            },
            '0'..='9' => {
                let start = i;
                while i < n && chars[i].is_ascii_digit() { i += 1; }
                let floating = chars.get(i) == Some(&'.') && chars.get(i+1).is_some_and(|c| c.is_ascii_digit());
                if floating {
                    i += 1;
                    while i < n && chars[i].is_ascii_digit() { i += 1; }
                    if matches!(chars.get(i), Some('e' | 'E')) {
                        i += 1;
                        if matches!(chars.get(i), Some('+' | '-')) { i += 1; }
                        let exp_start = i;
                        while i < n && chars[i].is_ascii_digit() { i += 1; }
                        if i == exp_start { return Err(ParseError::UnexpectedToken("Missing exponent digits".into())); }
                    }
                }
                let number: String = chars[start..i].iter().collect();
                if floating {
                    let value = crate::machine::numeric::Float::parse_literal(&number).map_err(|e| ParseError::UnexpectedToken(e.to_string()))?;
                    tokens.push(Token::Float(value));
                } else {
                    let value = number.parse::<i64>().map_err(|e| ParseError::UnexpectedToken(format!("Invalid number: {}", e)))?;
                    tokens.push(Token::Int(value));
                }
            },
            _ => {
                // Try symbolic operators.
                let rest: String = chars[i..].iter().collect();
                let mut matched = false;
                for op in SYMBOLIC_OPS.iter() {
                    if rest.starts_with(op) {
                        if *op == "|" {
                            tokens.push(Token::Bar);
                        } else {
                            tokens.push(Token::Op(op.to_string()));
                        }
                        i += op.len();
                        matched = true;
                        break;
                    }
                }
                if matched {
                    continue;
                }
                // Identifier: variable or atom (or keyword operator is/mod).
                if c.is_alphabetic() || c == '_' {
                    let mut ident = String::new();
                    while i < n && (chars[i].is_alphanumeric() || chars[i] == '_') {
                        ident.push(chars[i]);
                        i += 1;
                    }
                    if matches!(ident.as_str(), "is" | "mod" | "div" | "rem") {
                        tokens.push(Token::Op(ident));
                    } else if c.is_uppercase() || c == '_' {
                        tokens.push(Token::Var(ident));
                    } else {
                        tokens.push(Token::Atom(ident));
                    }
                } else {
                    return Err(ParseError::UnexpectedToken(format!("Unexpected character: {}", c)));
                }
            },
        }
    }
    Ok(tokens)
}

// ---------------------------------------------------------------------------
// Recursive-descent parser over tokens
// ---------------------------------------------------------------------------

struct Parser {
    tokens: Vec<Token>,
    pos: usize,
}

impl Parser {
    fn new(tokens: Vec<Token>) -> Self {
        Self { tokens, pos: 0 }
    }

    fn peek(&self) -> Option<&Token> {
        self.tokens.get(self.pos)
    }

    fn advance(&mut self) -> Option<Token> {
        let t = self.tokens.get(self.pos).cloned();
        if t.is_some() {
            self.pos += 1;
        }
        t
    }

    fn at_end(&self) -> bool {
        self.pos >= self.tokens.len()
    }

    fn expect_end(&self) -> Result<(), ParseError> {
        if self.at_end() {
            Ok(())
        } else {
            Err(ParseError::UnexpectedToken(format!(
                "Unexpected trailing tokens: {:?}", &self.tokens[self.pos..]
            )))
        }
    }

    /// Goal operators, weakest to strongest: ;, ->, comma, negation.
    /// Keep the existing AST's top-level conjunction vector for callers.
    fn parse_goals(&mut self) -> Result<Vec<Term>, ParseError> {
        fn flatten(term: Term, goals: &mut Vec<Term>) {
            match term {
                Term::Compound(f, args) if f == "," && args.len() == 2 => {
                    for arg in args { flatten(arg, goals); }
                },
                other => goals.push(other),
            }
        }
        let mut goals = Vec::new();
        flatten(self.parse_disjunction()?, &mut goals);
        Ok(goals)
    }
    fn parse_disjunction(&mut self) -> Result<Term, ParseError> {
        let left = self.parse_if_then()?;
        if matches!(self.peek(), Some(Token::Op(s)) if s == ";") {
            self.advance();
            Ok(Term::Compound(";".into(), vec![left, self.parse_disjunction()?]))
        } else { Ok(left) }
    }
    fn parse_if_then(&mut self) -> Result<Term, ParseError> {
        let left = self.parse_conjunction()?;
        if matches!(self.peek(), Some(Token::Op(s)) if s == "->") {
            self.advance();
            Ok(Term::Compound("->".into(), vec![left, self.parse_if_then()?]))
        } else { Ok(left) }
    }
    fn parse_conjunction(&mut self) -> Result<Term, ParseError> {
        let left = self.parse_control_atom()?;
        if matches!(self.peek(), Some(Token::Comma)) {
            self.advance();
            Ok(Term::Compound(",".into(), vec![left, self.parse_conjunction()?]))
        } else { Ok(left) }
    }
    fn parse_control_atom(&mut self) -> Result<Term, ParseError> {
        if matches!(self.peek(), Some(Token::Op(s)) if s == "\\+") {
            self.advance();
            Ok(Term::Compound("\\+".into(), vec![self.parse_control_atom()?]))
        } else { self.parse_expr() }
    }

    /// expr := additive (comparison-op additive)?
    /// Covers `is`, `=`, and the arithmetic comparisons at the lowest priority.
    fn parse_expr(&mut self) -> Result<Term, ParseError> {
        let left = self.parse_additive()?;
        if let Some(Token::Op(op)) = self.peek() {
            let op = op.clone();
            if matches!(op.as_str(), "is" | "=" | "<" | ">" | "=<" | ">=" | "=:=" | "=\\=") {
                self.advance();
                let right = self.parse_additive()?;
                return Ok(Term::Compound(op, vec![left, right]));
            }
        }
        Ok(left)
    }

    /// additive := multiplicative (('+'|'-') multiplicative)*
    fn parse_additive(&mut self) -> Result<Term, ParseError> {
        let mut left = self.parse_multiplicative()?;
        loop {
            match self.peek() {
                Some(Token::Op(op)) if op == "+" || op == "-" => {
                    let op = op.clone();
                    self.advance();
                    let right = self.parse_multiplicative()?;
                    left = Term::Compound(op, vec![left, right]);
                },
                _ => break,
            }
        }
        Ok(left)
    }

    /// multiplicative := primary (('*'|'/'|'mod') primary)*
    fn parse_multiplicative(&mut self) -> Result<Term, ParseError> {
        let mut left = self.parse_primary()?;
        loop {
            match self.peek() {
                Some(Token::Op(op)) if matches!(op.as_str(), "*" | "/" | "//" | "div" | "mod" | "rem") => {
                    let op = op.clone();
                    self.advance();
                    let right = self.parse_primary()?;
                    left = Term::Compound(op, vec![left, right]);
                },
                _ => break,
            }
        }
        Ok(left)
    }

    /// primary := int | var | atom | atom '(' expr-list ')' | '(' expr ')'
    ///          | list | '-' primary
    fn parse_primary(&mut self) -> Result<Term, ParseError> {
        match self.advance() {
            Some(Token::Int(n)) => Ok(Term::Number(n)),
            Some(Token::Float(n)) => Ok(Term::Float(n)),
            Some(Token::Var(name)) => Ok(Term::Var(name)),
            Some(Token::Atom(name)) => self.parse_named_term(name),
            Some(Token::Op(name)) if matches!(self.peek(), Some(Token::LParen)) => self.parse_named_term(name),
            Some(Token::LParen) => {
                let inner = self.parse_disjunction()?;
                match self.advance() {
                    Some(Token::RParen) => Ok(inner),
                    other => Err(ParseError::UnexpectedToken(format!(
                        "Expected ')', found {:?}", other
                    ))),
                }
            },
            Some(Token::LBracket) => self.parse_list(),
            Some(Token::Op(op)) if op == "+" => {
                Ok(Term::Compound("+".into(), vec![self.parse_primary()?]))
            },
            Some(Token::Op(op)) if op == "-" => {
                // Unary minus: fold into the literal when possible.
                match self.parse_primary()? {
                    Term::Number(n) => n.checked_neg().map(Term::Number).ok_or_else(|| ParseError::UnexpectedToken("Integer overflow".into())),
                    Term::Float(n) => Ok(Term::Float(crate::machine::numeric::Float::new(-n.value()).unwrap())),
                    other => Ok(Term::Compound("-".to_string(), vec![other])),
                }
            },
            other => Err(ParseError::UnexpectedToken(format!(
                "Unexpected token in term: {:?}", other
            ))),
        }
    }

    fn parse_named_term(&mut self, name: String) -> Result<Term, ParseError> {
        if matches!(self.peek(), Some(Token::LParen)) {
            self.advance(); // '('
            let mut args = vec![self.parse_expr()?];
            loop {
                match self.advance() {
                    Some(Token::Comma) => args.push(self.parse_expr()?),
                    Some(Token::RParen) => break,
                    other => return Err(ParseError::UnexpectedToken(format!(
                        "Expected ',' or ')' in argument list, found {:?}", other
                    ))),
                }
            }
            Ok(Term::Compound(name, args))
        } else {
            Ok(Term::Atom(name))
        }
    }


    /// list := '[' ']' | '[' expr (',' expr)* ('|' expr)? ']'
    /// The opening bracket has already been consumed.
    fn parse_list(&mut self) -> Result<Term, ParseError> {
        if matches!(self.peek(), Some(Token::RBracket)) {
            self.advance();
            return Ok(Term::Atom("[]".to_string()));
        }
        let mut items = vec![self.parse_expr()?];
        let mut tail = Term::Atom("[]".to_string());
        loop {
            match self.advance() {
                Some(Token::Comma) => items.push(self.parse_expr()?),
                Some(Token::Bar) => {
                    tail = self.parse_expr()?;
                    match self.advance() {
                        Some(Token::RBracket) => break,
                        other => return Err(ParseError::UnexpectedToken(format!(
                            "Expected ']' after list tail, found {:?}", other
                        ))),
                    }
                },
                Some(Token::RBracket) => break,
                other => return Err(ParseError::UnexpectedToken(format!(
                    "Expected ',', '|' or ']' in list, found {:?}", other
                ))),
            }
        }
        // Fold right into '.'/2 cells.
        let mut list = tail;
        for item in items.into_iter().rev() {
            list = Term::Compound(".".to_string(), vec![item, list]);
        }
        Ok(list)
    }

    /// clause := '?-' goals | expr (':-' goals)?
    fn parse_clause(&mut self) -> Result<Clause, ParseError> {
        if matches!(self.peek(), Some(Token::Op(op)) if op == "?-") {
            self.advance();
            let goals = self.parse_goals()?;
            self.expect_end()?;
            return Ok(Clause::Directive { goals });
        }
        let head = self.parse_expr()?;
        if matches!(self.peek(), Some(Token::Op(op)) if op == ":-") {
            self.advance();
            let body = self.parse_goals()?;
            self.expect_end()?;
            Ok(Clause::Rule { head, body })
        } else {
            self.expect_end()?;
            Ok(Clause::Fact { head })
        }
    }
}

// ---------------------------------------------------------------------------
// Program splitting (text level)
// ---------------------------------------------------------------------------

/// Replace comments with layout without recognizing comment markers in atoms.
fn strip_comments(input: &str) -> Result<String, ParseError> {
    let mut chars = input.chars().peekable();
    let mut out = String::new();
    let mut quoted = false;
    while let Some(c) = chars.next() {
        if quoted {
            out.push(c);
            if c == '\\' {
                if let Some(next) = chars.next() { out.push(next); }
            } else if c == '\'' { quoted = false; }
        } else if c == '\'' { quoted = true; out.push(c); }
        else if c == '%' {
            for next in chars.by_ref() { if next == '\n' { break; } }
            out.push('\n');
        } else if c == '/' && chars.peek() == Some(&'*') {
            chars.next();
            let mut closed = false;
            while let Some(next) = chars.next() {
                if next == '*' && chars.peek() == Some(&'/') { chars.next(); closed = true; break; }
            }
            if !closed { return Err(ParseError::UnexpectedToken("Unterminated block comment".into())); }
            out.push(' ');
        } else { out.push(c); }
    }
    Ok(out)
}

/// Splits a string on top-level periods ('.') — those not inside quotes,
/// parentheses, or brackets, and not part of a decimal number.
fn split_clauses(s: &str) -> Vec<String> {
    let mut clauses = Vec::new();
    let mut start = 0;
    let mut in_quote = false;
    let mut depth: i32 = 0;
    let chars: Vec<char> = s.chars().collect();
    let len = chars.len();

    for i in 0..len {
        let c = chars[i];
        match c {
            '\'' => in_quote = !in_quote,
            '(' | '[' if !in_quote => depth += 1,
            ')' | ']' if !in_quote => {
                if depth > 0 {
                    depth -= 1;
                }
            }
            '.' if !in_quote && depth == 0 => {
                // Check if this period is part of a decimal.
                let is_decimal = if i > 0 && i + 1 < len {
                    chars[i - 1].is_ascii_digit() && chars[i + 1].is_ascii_digit()
                } else {
                    false
                };
                if !is_decimal {
                    let clause = s[char_offset(s, start)..char_offset(s, i)].trim();
                    if !clause.is_empty() {
                        clauses.push(clause.to_string());
                    }
                    start = i + 1;
                }
            }
            _ => {}
        }
    }
    if start < len {
        let clause = s[char_offset(s, start)..].trim();
        if !clause.is_empty() {
            clauses.push(clause.to_string());
        }
    }
    clauses
}

/// Converts a char index into a byte offset (the splitter walks chars).
fn char_offset(s: &str, char_idx: usize) -> usize {
    s.char_indices().nth(char_idx).map_or(s.len(), |(b, _)| b)
}

/// Splits the input into clause strings. Comment text (`%` to end of line and
/// `/* ... */` block comments) is removed, and
/// the result is split on top-level periods. The program must end with a
/// period.
pub fn split_program_into_clauses(input: &str) -> Result<Vec<String>, ParseError> {
    let program = strip_comments(input)?;
    let program = program.trim();
    if program.is_empty() { return Ok(Vec::new()); }
    if !program.ends_with('.') {
        return Err(ParseError::UnexpectedToken("Clause must end with a period".to_string()));
    }
    Ok(split_clauses(&program))
}

// ---------------------------------------------------------------------------
// Public API
// ---------------------------------------------------------------------------

/// Parses a single term from the given input string.
pub fn parse_term(input: &str) -> Result<Term, ParseError> {
    let s = input.trim();
    if s.is_empty() {
        return Err(ParseError::IncompleteInput);
    }
    let tokens = tokenize(s)?;
    let mut parser = Parser::new(tokens);
    let term = parser.parse_disjunction()?;
    parser.expect_end()?;
    validate_numbers(&term)?;
    Ok(term)
}

/// Parses an entire Prolog program: facts, rules, and `?-` directives.
pub fn parse_program(input: &str) -> Result<Vec<Clause>, ParseError> {
    let clause_strings = split_program_into_clauses(input)?;
    let mut clauses = Vec::new();
    for clause_str in clause_strings {
        let tokens = tokenize(&clause_str)?;
        if tokens.is_empty() {
            continue;
        }
        let mut parser = Parser::new(tokens);
        let clause = parser.parse_clause()?;
        match &clause {
            Clause::Fact { head } => validate_numbers(head)?,
            Clause::Rule { head, body } => {
                validate_numbers(head)?;
                for goal in body { validate_numbers(goal)?; }
            },
            Clause::Directive { goals } => {
                for goal in goals { validate_numbers(goal)?; }
            },
        }
        clauses.push(clause);
    }
    Ok(clauses)
}

fn validate_numbers(term: &Term) -> Result<(), ParseError> {
    match term {
        Term::Number(n) => { crate::machine::arithmetic::checked_integer(*n)
            .map_err(|e| ParseError::UnexpectedToken(e.to_string()))?; },
        Term::Compound(_, args) => { for arg in args { validate_numbers(arg)?; } },
        _ => {},
    }
    Ok(())
}
