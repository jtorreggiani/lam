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

use crate::ast::{Clause, Term};

/// Errors that can occur during parsing.
#[derive(Debug)]
pub enum ParseError {
    /// An expected token was missing or the syntax was incorrect.
    UnexpectedToken(String),
    /// The input was empty.
    IncompleteInput,
    /// Valid numeric syntax whose value cannot be represented by this processor.
    NumberRepresentation,
}
impl ParseError {
    pub(crate) fn into_input_error(
        self,
        syntax_detail: String,
    ) -> crate::machine::error_handling::MachineError {
        use crate::machine::term::Term as RuntimeTerm;
        let formal = match self {
            Self::NumberRepresentation => {
                RuntimeTerm::compound("representation_error", vec![RuntimeTerm::str("number")])
            }
            _ => RuntimeTerm::compound("syntax_error", vec![RuntimeTerm::str(syntax_detail)]),
        };
        super::library::error(formal)
    }
}

fn integer_literal_error(error: std::num::ParseIntError) -> ParseError {
    match error.kind() {
        std::num::IntErrorKind::PosOverflow | std::num::IntErrorKind::NegOverflow => {
            ParseError::NumberRepresentation
        }
        _ => ParseError::UnexpectedToken(error.to_string()),
    }
}

// ---------------------------------------------------------------------------
// Tokenizer
// ---------------------------------------------------------------------------

#[derive(Debug, Clone, PartialEq)]
enum Token {
    Atom(String),
    Text(String),
    Var(String),
    Int(i64),
    Float(crate::machine::numeric::Float),
    LParen,
    GroupOpen,
    RParen,
    LBracket,
    RBracket,
    LBrace,
    RBrace,
    Comma,
    Bar,
    /// `:-`, `?-`, `is`, `=`, `<`, `>`, `=<`, `>=`, `=:=`, `=\=`, `+`, `-`,
    /// `*`, `/`, `mod`
    Op(String),
}

// Shared unsigned numeric token scanner. The caller owns surrounding syntax.
fn numeric_token(chars: &[char], start: usize) -> Result<(Token, usize), ParseError> {
    let mut i = start;
    let n = chars.len();
    let c = chars[i];
    let token = (|| -> Result<Token, ParseError> {
        let quote_code = chars.get(i + 2) == Some(&'\'');
        let continued_atom = chars.get(i + 2..i + 4) == Some(&['\\', '\n']);
        if c == '0'
            && chars.get(i + 1) == Some(&'\'')
            && (!quote_code || chars.get(i + 3) == Some(&'\''))
            && !continued_atom
        {
            i += 2;
            let value = if chars.get(i) == Some(&'\\') {
                i += 1;
                super::strings::escape_char(&chars, &mut i)
                    .map_err(ParseError::UnexpectedToken)?
                    .ok_or_else(|| ParseError::UnexpectedToken("Empty character code".into()))?
            } else {
                let c = *chars
                    .get(i)
                    .ok_or_else(|| ParseError::UnexpectedToken("Missing character code".into()))?;
                if c.is_control() {
                    return Err(ParseError::UnexpectedToken(
                        "Unescaped control character in character code".into(),
                    ));
                }
                i += if c == '\'' { 2 } else { 1 };
                c
            };
            return Ok(Token::Int(value as i64));
        }
        if c == '0' && matches!(chars.get(i + 1), Some('x' | 'o' | 'b')) {
            let base = match chars[i + 1] {
                'x' => 16,
                'o' => 8,
                _ => 2,
            };
            i += 2;
            let start = i;
            while i < n && chars[i].is_digit(base) {
                i += 1;
            }
            let text: String = chars[start..i].iter().collect();
            let value = i64::from_str_radix(&text, base).map_err(integer_literal_error)?;
            return Ok(Token::Int(value));
        }
        let start = i;
        while i < n && chars[i].is_ascii_digit() {
            i += 1;
        }
        let floating =
            chars.get(i) == Some(&'.') && chars.get(i + 1).is_some_and(|c| c.is_ascii_digit());
        if floating {
            i += 1;
            while i < n && chars[i].is_ascii_digit() {
                i += 1;
            }
            if matches!(chars.get(i), Some('e' | 'E')) {
                i += 1;
                if matches!(chars.get(i), Some('+' | '-')) {
                    i += 1;
                }
                let exp_start = i;
                while i < n && chars[i].is_ascii_digit() {
                    i += 1;
                }
                if i == exp_start {
                    return Err(ParseError::UnexpectedToken(
                        "Missing exponent digits".into(),
                    ));
                }
            }
        }
        let number: String = chars[start..i].iter().collect();
        if floating {
            let value = crate::machine::numeric::Float::parse_literal(&number)
                .map_err(|_| ParseError::NumberRepresentation)?;
            Ok(Token::Float(value))
        } else {
            let value = number.parse::<i64>().map_err(integer_literal_error)?;
            Ok(Token::Int(value))
        }
    })()?;
    Ok((token, i))
}


fn tokenize(input: &str) -> Result<Vec<Token>, ParseError> {
    let chars: Vec<char> = input.chars().collect();
    let mut tokens = Vec::new();
    let mut i = 0;
    let n = chars.len();

    // Multi-character symbolic operators, longest first.
    const SYMBOLIC_OPS: &[&str] = &["\\==", "\\=", "@=<", "@>=", "@<", "@>", "^", "==", "=..", "\\+", ":-", "?-", "=:=", "=\\=", "=<", ">=", "=", "<", ">", "|"];

    while i < n {
        let c = chars[i];
        if c.is_whitespace() {
            i += 1;
            continue;
        }
        if "#$&*+-./:<=>?@^~\\".contains(c) {
            let start=i;
            while i<n && "#$&*+-./:<=>?@^~\\".contains(chars[i]) {i+=1;}
            tokens.push(Token::Op(chars[start..i].iter().collect()));continue;
        }
        match c {
            '(' => { tokens.push(if i>0 && chars[i-1].is_whitespace(){Token::GroupOpen}else{Token::LParen}); i += 1; },
            ')' => { tokens.push(Token::RParen); i += 1; },
            '{' => { tokens.push(Token::LBrace); i += 1; },
            '}' => { tokens.push(Token::RBrace); i += 1; },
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
            '\'' | '"' => {
                let (value,end)=super::strings::quoted(&chars,i).map_err(ParseError::UnexpectedToken)?;
                tokens.push(if c=='\''{Token::Atom(value)}else{Token::Text(value)});i=end;
            },
            '0'..='9' => {
                let (token, end) = numeric_token(&chars, i)?;
                tokens.push(token);
                i = end;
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

struct Parser<'a> {
    tokens: std::vec::IntoIter<Token>,
    operators: &'a super::operators::Operators,
    double_quotes: &'a str,
}

impl<'a> Parser<'a> {
    // Directives change the reader only between clauses. Borrow the current
    // settings for this parse instead of rebuilding the operator table.
    fn new(tokens: Vec<Token>, operators: &'a super::operators::Operators, double_quotes: &'a str) -> Self {
        Self { tokens: tokens.into_iter(), operators, double_quotes }
    }

    fn peek(&self) -> Option<&Token> {
        self.tokens.as_slice().first()
    }

    fn advance(&mut self) -> Option<Token> {
        self.tokens.next()
    }

    fn at_end(&self) -> bool {
        self.tokens.len() == 0
    }

    fn expect_end(&self) -> Result<(), ParseError> {
        if self.at_end() {
            Ok(())
        } else {
            Err(ParseError::UnexpectedToken(format!(
                "Unexpected trailing tokens: {:?}", self.tokens.as_slice()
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
    fn parse_disjunction(&mut self)->Result<Term,ParseError>{Ok(self.parse_operator(1200)?.0)}
    fn parse_expr(&mut self)->Result<Term,ParseError>{Ok(self.parse_operator(999)?.0)}
    fn operator_name(token:&Token)->Option<&str>{match token {Token::Atom(s)|Token::Op(s)=>Some(s),Token::Comma=>Some(","),Token::Bar=>Some("|"),_=>None}}
    fn parse_operator(&mut self,max:u16)->Result<(Term,u16),ParseError>{
        let prefix=self.peek().and_then(Self::operator_name).and_then(|name|self.operators.0.get(name).and_then(|ops|ops.iter().find(|(p,s)|*p<=max&&s.starts_with('f'))).map(|(p,s)|(name.to_string(),*p,s.clone())));
        let has_operand=!matches!(self.tokens.as_slice().get(1),None|Some(Token::Comma|Token::RParen|Token::RBracket|Token::RBrace|Token::Bar));
        let (mut left,mut priority)=if let Some((name,p,s))=prefix.filter(|_|has_operand&&!matches!(self.tokens.as_slice().get(1),Some(Token::LParen))) {
            self.advance();
            let numeric_token = matches!(self.peek(), Some(Token::Int(_) | Token::Float(_)));
            let arg=self.parse_operator(if s=="fx"{p-1}else{p})?.0;
            let value=match (name.as_str(),arg){("-",Term::Number(n)) if numeric_token=>Term::Number(n.checked_neg().ok_or_else(||ParseError::UnexpectedToken("Integer overflow".into()))?),("-",Term::Float(n)) if numeric_token=>Term::Float(crate::machine::numeric::Float::new(-n.value()).unwrap()),(_,arg)=>Term::Compound(name,vec![arg])};
            (value,p)
        }else{(self.parse_primary()?,0)};
        loop {
            let op=self.peek().and_then(Self::operator_name).and_then(|name|self.operators.0.get(name).and_then(|ops|ops.iter().find(|(p,s)|*p<=max&&!s.starts_with('f')&&(priority<*p||(s.starts_with('y')&&priority==*p)))).map(|(p,s)|(name.to_string(),*p,s.clone())));
            let Some((name,p,s))=op else{break;};self.advance();
            if s.ends_with('f'){left=Term::Compound(name,vec![left]);}
            else{let right=self.parse_operator(if s.ends_with('x'){p-1}else{p})?.0;left=Term::Compound(name,vec![left,right]);}
            priority=p;
        }
        Ok((left,priority))
    }

    /// primary := int | var | atom | atom '(' expr-list ')' | '(' expr ')'
    ///          | list | '-' primary
    fn parse_primary(&mut self) -> Result<Term, ParseError> {
        match self.advance() {
            Some(Token::Int(n)) => Ok(Term::Number(n)),
            Some(Token::Float(n)) => Ok(Term::Float(n)),
            Some(Token::Var(name)) => Ok(Term::Var(name)),
            Some(Token::Text(text)) => {
                if self.double_quotes=="atom"{return Ok(Term::Atom(text));}
                let mut tail=Term::Atom("[]".into());for c in text.chars().rev(){let head=if self.double_quotes=="chars"{Term::Atom(c.to_string())}else{Term::Number(c as i64)};tail=Term::Compound(".".into(),vec![head,tail]);}Ok(tail)
            },
            Some(Token::Atom(name)) => self.parse_named_term(name),
            Some(Token::Op(name)) => self.parse_named_term(name),
            Some(Token::LParen | Token::GroupOpen) => {
                let inner = self.parse_rule_term()?;
                match self.advance() {
                    Some(Token::RParen) => Ok(inner),
                    other => Err(ParseError::UnexpectedToken(format!(
                        "Expected ')', found {:?}", other
                    ))),
                }
            },
            Some(Token::LBrace) => {
                if matches!(self.peek(), Some(Token::RBrace)) {
                    self.advance();
                    Ok(Term::Atom("{}".into()))
                } else {
                    let inner = self.parse_disjunction()?;
                    match self.advance() {
                        Some(Token::RBrace) => Ok(Term::Compound("{}".into(), vec![inner])),
                        other => Err(ParseError::UnexpectedToken(format!("Expected closing brace, found {other:?}"))),
                    }
                }
            },
            Some(Token::LBracket) => self.parse_list(),
            other => Err(ParseError::UnexpectedToken(format!(
                "Unexpected token in term: {:?}", other
            ))),
        }
    }

    fn parse_rule_term(&mut self)->Result<Term,ParseError> {
        let head=self.parse_disjunction()?;
        if matches!(self.peek(),Some(Token::Op(s)) if s==":-"){self.advance();return Ok(Term::Compound(":-".into(),vec![head,self.parse_disjunction()?]));}
        Ok(head)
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
        if matches!(self.peek(),Some(Token::Op(op)) if op==":-") {
            self.advance();
            let goal=if matches!(self.peek(),Some(Token::Atom(s)) if s=="dynamic") && !matches!(self.tokens.as_slice().get(1),Some(Token::LParen)) {
                self.advance();Term::Compound("dynamic".into(),vec![self.parse_disjunction()?])
            } else {self.parse_disjunction()?};
            self.expect_end()?;return Ok(Clause::Declaration{goal});
        }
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
fn strip_comments(input:&str)->Result<String,ParseError>{
    let chars:Vec<_>=input.chars().collect();let mut out=String::new();let mut i=0;
    while i<chars.len(){
        if chars[i]=='0'&&chars.get(i+1)==Some(&'\''){let start=i;i+=2;if chars.get(i)==Some(&'\\'){i+=1;super::strings::escape_char(&chars,&mut i).map_err(ParseError::UnexpectedToken)?;}else{i+=1;}out.extend(chars[start..i.min(chars.len())].iter());continue;}
        if matches!(chars[i],'\''|'"'){let start=i;let (_,end)=super::strings::quoted(&chars,i).map_err(ParseError::UnexpectedToken)?;i=end;out.extend(chars[start..i].iter());continue;}
        if chars[i]=='%'{while i<chars.len()&&chars[i]!='\n'{i+=1;}out.push('\n');continue;}
        if chars[i]=='/'&&chars.get(i+1)==Some(&'*'){i+=2;while i+1<chars.len()&&!(chars[i]=='*'&&chars[i+1]=='/'){i+=1;}if i+1>=chars.len(){return Err(ParseError::UnexpectedToken("Unterminated block comment".into()));}i+=2;out.push(' ');continue;}
        out.push(chars[i]);i+=1;
    }Ok(out)
}

fn split_clauses(s:&str)->Vec<String>{
    let chars:Vec<_>=s.chars().collect();let mut out=Vec::new();let mut start=0;let mut i=0;let mut depth=0;
    while i<chars.len(){
        if chars[i]=='0'&&chars.get(i+1)==Some(&'\''){i+=2;if chars.get(i)==Some(&'\\'){i+=1;let _=super::strings::escape_char(&chars,&mut i);}else{i+=1;}continue;}
        if matches!(chars[i],'\''|'"'){if let Ok((_,end))=super::strings::quoted(&chars,i){i=end;continue;}}
        match chars[i]{'('| '['=>depth+=1,')'|']'=>depth-=1,'.' if depth==0=>{
            let decimal=i>0&&chars[i-1].is_ascii_digit()&&chars.get(i+1).is_some_and(|c|c.is_ascii_digit());
            let univ=(i>0&&chars[i-1]=='='&&chars.get(i+1)==Some(&'.'))||(i>1&&chars[i-1]=='.'&&chars[i-2]=='=');
            if !decimal&&!univ{let clause:String=chars[start..i].iter().collect();if !clause.trim().is_empty(){out.push(clause.trim().into());}start=i+1;}
        },_=>{}}i+=1;
    }
    let tail:String=chars[start..].iter().collect();if !tail.trim().is_empty(){out.push(tail.trim().into());}out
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

/// Numeric conversion has a narrower grammar than a general Prolog term.
/// Leading layout/comments are allowed; after an optional minus only layout
/// characters may precede the unsigned token. No trailing text is accepted.
pub(crate) fn parse_number_text(input: &str) -> Result<Term, ParseError> {
    let chars: Vec<_> = input.chars().collect();
    let mut pos = 0;
    loop {
        while chars.get(pos).is_some_and(|c| c.is_whitespace()) {
            pos += 1;
        }
        if chars.get(pos) == Some(&'%') {
            while chars.get(pos).is_some_and(|c| *c != '\n') {
                pos += 1;
            }
        } else if chars.get(pos..pos + 2) == Some(&['/', '*']) {
            pos += 2;
            while pos < chars.len() && chars.get(pos..pos + 2) != Some(&['*', '/']) {
                pos += 1;
            }
            if pos == chars.len() {
                return Err(ParseError::IncompleteInput);
            }
            pos += 2;
        } else {
            break;
        }
    }
    let negative = chars.get(pos) == Some(&'-');
    if negative {
        pos += 1;
        while chars.get(pos).is_some_and(|c| c.is_whitespace()) {
            pos += 1;
        }
    }
    if !chars.get(pos).is_some_and(|c| c.is_ascii_digit()) {
        return Err(ParseError::UnexpectedToken("Expected numeric token".into()));
    }
    let (token, end) = numeric_token(&chars, pos)?;
    if end != chars.len() {
        return Err(ParseError::UnexpectedToken("Trailing numeric text".into()));
    }
    let term = match token {
        Token::Int(n) => Term::Number(if negative {
            n.checked_neg()
                .ok_or_else(|| ParseError::UnexpectedToken("Integer overflow".into()))?
        } else {
            n
        }),
        Token::Float(n) => Term::Float(if negative {
            crate::machine::numeric::Float::new(-n.value())
                .map_err(|e| ParseError::UnexpectedToken(e.to_string()))?
        } else {
            n
        }),
        _ => unreachable!("numeric scanner only returns numeric tokens"),
    };
    validate_numbers(&term)?;
    Ok(term)
}

/// Parses a single term from the given input string.
pub fn parse_term(input: &str) -> Result<Term, ParseError> {
    let s = input.trim();
    if s.is_empty() {
        return Err(ParseError::IncompleteInput);
    }
    let tokens = tokenize(s)?;
    let operators = Default::default();
    let mut parser = Parser::new(tokens, &operators, "codes");
    let term = parser.parse_disjunction()?;
    parser.expect_end()?;
    validate_numbers(&term)?;
    Ok(term)
}

/// Parse a term using the processor's current reader settings.
pub(crate) fn parse_term_in_context(input: &str, operators: &super::operators::Operators, double_quotes: &str) -> Result<Term, ParseError> {
    let mut parser = Parser::new(tokenize(input)?, operators, double_quotes);
    let term = parser.parse_disjunction()?;
    parser.expect_end()?;
    validate_numbers(&term)?;
    Ok(term)
}

/// Reader state shared by successive source files and textual includes.
pub(crate) struct SourceReader {
    conversions: std::collections::BTreeMap<char,char>,
    conversion_enabled: bool,
    operators: super::operators::Operators,
    double_quotes: String,
}
impl Default for SourceReader {
    fn default() -> Self { Self { conversions: Default::default(), conversion_enabled: false, operators: Default::default(), double_quotes: "codes".into() } }
}
impl SourceReader {
    pub(crate) fn next_clause(&mut self, chars: &mut std::str::Chars<'_>) -> Result<Option<Clause>, ParseError> {
        let clause_str = super::term_io::scan_term(|mode| {
            // Cloning a UTF-8 cursor for lookahead copies only its bounds.
            Ok(match mode {
                0 => chars.next(),
                2 => chars.clone().nth(1),
                _ => chars.clone().next(),
            })
        }, true, if self.conversion_enabled {Some(&self.conversions)} else {None})
            .map_err(|e| {
                use crate::machine::{error_handling::MachineError, term::Term as RuntimeTerm};
                let incomplete = matches!(&e, MachineError::Exception(RuntimeTerm::Compound(_, outer))
                    if matches!(outer.first(), Some(RuntimeTerm::Compound(f, args))
                        if f.as_ref()=="syntax_error" && matches!(args.first(),Some(RuntimeTerm::Str(s)) if s.as_ref()=="unexpected_end_of_file")));
                ParseError::UnexpectedToken(if incomplete {"Clause must end with a period".into()} else {format!("{e:?}")})
            })?;
        let Some(clause_str) = clause_str else { return Ok(None); };
        let tokens = tokenize(&clause_str)?;
        if tokens.is_empty() { return Ok(None); }
        let mut parser = Parser::new(tokens, &self.operators, &self.double_quotes);
        let clause = parser.parse_clause()?;
        if let Clause::Declaration{goal:Term::Compound(f,args)}=&clause {
            if f=="char_conversion" && args.len()==2 {
                if let (Term::Atom(from),Term::Atom(to))=(&args[0],&args[1]) {
                    let mut a=from.chars(); let mut b=to.chars();
                    if let (Some(from),None,Some(to),None)=(a.next(),a.next(),b.next(),b.next()) {
                        if from==to {self.conversions.remove(&from);} else {self.conversions.insert(from,to);}
                    }
                }
            }
            if f=="set_prolog_flag" && args.len()==2 && matches!(&args[0],Term::Atom(n) if n=="char_conversion") {
                if let Term::Atom(value)=&args[1] { if matches!(value.as_str(),"on"|"off") {self.conversion_enabled=value=="on";} }
            }
            if f=="set_prolog_flag" && args.len()==2 && matches!(&args[0],Term::Atom(n) if n=="double_quotes") {
                if let Term::Atom(value)=&args[1]{if matches!(value.as_str(),"codes"|"chars"|"atom"){self.double_quotes=value.clone();}}
            }
            if f=="op" && args.len()==3 {
                if let (Term::Number(p),Term::Atom(spec))=(&args[0],&args[1]) {
                    if !(0..=1200).contains(p)||!matches!(spec.as_str(),"fx"|"fy"|"xf"|"yf"|"xfx"|"xfy"|"yfx"){return Err(ParseError::UnexpectedToken("Invalid operator declaration".into()));}
                    let mut names=Vec::new();
                    fn collect(t:&Term,out:&mut Vec<String>)->bool{match t{Term::Atom(s) if s=="[]"=>true,Term::Atom(s)=>{out.push(s.clone());true},Term::Compound(f,a) if f=="."&&a.len()==2=>collect(&a[0],out)&&collect(&a[1],out),_=>false}}
                    if !collect(&args[2],&mut names){return Err(ParseError::UnexpectedToken("Invalid operator names".into()));}
                    for name in names {self.operators.set(*p as u16,spec,&name);}
                }else{return Err(ParseError::UnexpectedToken("Non-ground operator declaration".into()));}
            }
        }
        match &clause {
            Clause::Declaration { goal } => validate_numbers(goal)?,
            Clause::Fact { head } => validate_numbers(head)?,
            Clause::Rule { head, body } => {
                validate_numbers(head)?;
                for goal in body { validate_numbers(goal)?; }
            },
            Clause::Directive { goals } => {
                for goal in goals { validate_numbers(goal)?; }
            },
        }
        Ok(Some(clause))
    }
}

/// Parses source without resolving external file directives.
pub fn parse_program(input: &str) -> Result<Vec<Clause>, ParseError> {
    let mut reader = SourceReader::default();
    let mut chars = input.chars();
    let mut clauses = Vec::new();
    while let Some(clause) = reader.next_clause(&mut chars)? { clauses.push(clause); }
    Ok(clauses)
}

fn validate_numbers(term: &Term) -> Result<(), ParseError> {
    match term {
        Term::Number(n) => { crate::machine::arithmetic::checked_integer(*n)
            .map_err(|_| ParseError::NumberRepresentation)?; },
        Term::Compound(_, args) => { for arg in args { validate_numbers(arg)?; } },
        _ => {},
    }
    Ok(())
}
