//! Hand-rolled tokenizer and recursive-descent parser for the English
//! surface, in the style of the Prolog frontend's parser. There are no
//! statement labels: the opening tokens of a sentence decide what it is,
//! so the grammar stays deterministic while reading as plain English.
//!
//!   A <kind> is a kind of <kind>.                      (kind declaration)
//!   A <kind> can <verbinf> a <kind>.                   (relation declaration)
//!   [The] <Name> is a <kind>.                          (name declaration)
//!   [The] <Name> <verb3s> [the] <Name>.                (fact)
//!   If a <kind> <verb3s> a <kind>, then the <kind> is a <kind>.
//!   If a person called X knows a person called Y and Y likes X, then X trusts Y.
//!   Does [the] <Name> <verbinf> [the] <Name>?
//!   Is [the] <Name> a <kind>?
//!   Who <verb3s> [the] <Name>?
//!   What <verb3s> [the] <Name>?
//!   What does [the] <Name> <verbinf>?
//!   What is a <kind>?
//!   Let cost(hours) = hours * 12.50.
//!   What is cost(4)?
//!   Is cost(4) <= 100?
//!
//! Sentences starting with `a`/`an` declare, `if` states a rule,
//! `is`/`does`/`what`/`who` ask, and a name states a fact — except `is a`
//! after the name, which declares the name's kind. `#` starts a comment
//! running to end of line. Every sentence is type-checked against the
//! lexicon as it is parsed, so a program that parses is well-typed.

mod math;

use crate::ast::{Arg, Atom, Item, Pred, Program, Question, Rule};
use crate::lexicon::Lexicon;

struct Token {
    text: String,
    line: usize,
}

fn tokenize(source: &str) -> Result<Vec<Token>, String> {
    let mut tokens = Vec::new();
    for (index, raw_line) in source.lines().enumerate() {
        let line = index + 1;
        let text = raw_line.split('#').next().unwrap_or("");
        let mut chars = text.chars().peekable();
        while let Some(&c) = chars.peek() {
            if c.is_whitespace() {
                chars.next();
            } else if c.is_ascii_alphabetic() || c == '_' {
                let mut word = String::new();
                while let Some(&c) = chars.peek() {
                    if c.is_ascii_alphanumeric() || c == '_' {
                        word.push(c);
                        chars.next();
                    } else {
                        break;
                    }
                }
                tokens.push(Token { text: word, line });
            } else if c.is_ascii_digit() {
                let mut number = String::new();
                while chars.peek().is_some_and(char::is_ascii_digit) {
                    number.push(chars.next().unwrap());
                }
                // A period terminates a sentence unless followed by a digit.
                if chars.peek() == Some(&'.')
                    && chars.clone().nth(1).is_some_and(|c| c.is_ascii_digit())
                {
                    number.push(chars.next().unwrap());
                    while chars.peek().is_some_and(char::is_ascii_digit) {
                        number.push(chars.next().unwrap());
                    }
                }
                if matches!(chars.peek(), Some('e' | 'E')) {
                    number.push(chars.next().unwrap());
                    if matches!(chars.peek(), Some('+' | '-')) {
                        number.push(chars.next().unwrap());
                    }
                    if !chars.peek().is_some_and(char::is_ascii_digit) {
                        return Err(format!("line {line}: missing exponent digits"));
                    }
                    while chars.peek().is_some_and(char::is_ascii_digit) {
                        number.push(chars.next().unwrap());
                    }
                }
                tokens.push(Token { text: number, line });
            } else if "+-*/^%=!<>".contains(c) {
                chars.next();
                let mut text = c.to_string();
                if matches!(
                    (c, chars.peek()),
                    ('/', Some('/')) | ('*', Some('*')) | ('<' | '>' | '!', Some('='))
                ) {
                    text.push(chars.next().unwrap());
                }
                tokens.push(Token { text, line });
            } else if matches!(c, '.' | ':' | '?' | ',' | '(' | ')') {
                chars.next();
                tokens.push(Token {
                    text: c.to_string(),
                    line,
                });
            } else {
                return Err(format!("line {line}: unexpected character '{c}'"));
            }
        }
    }
    Ok(tokens)
}

pub fn parse(source: &str) -> Result<(Program, Lexicon), String> {
    let mut parser = Parser {
        tokens: tokenize(source)?,
        pos: 0,
        lexicon: Lexicon::new(),
        program: Program::default(),
        formulas: Default::default(),
    };
    parser.run()?;
    Ok((parser.program, parser.lexicon))
}

#[derive(Default)]
struct RuleScope {
    kinds: Vec<String>,
    labels: std::collections::HashMap<String, usize>,
}

struct Parser {
    tokens: Vec<Token>,
    pos: usize,
    lexicon: Lexicon,
    program: Program,
    formulas: std::collections::HashMap<String, usize>,
}

impl Parser {
    fn run(&mut self) -> Result<(), String> {
        while self.pos < self.tokens.len() {
            let first = self.tokens[self.pos].text.to_lowercase();
            match first.as_str() {
                "a" | "an" => self.parse_declaration()?,
                "let"
                    if self
                        .tokens
                        .get(self.pos + 2)
                        .is_some_and(|t| matches!(t.text.as_str(), "=" | "(")) =>
                {
                    let formula = self.formula()?;
                    self.expect(".")?;
                    self.program.items.push(formula);
                }
                "if" => {
                    let item = self.parse_rule()?;
                    self.expect(".")?;
                    self.program.items.push(item);
                }
                // Older programs may declare a person named Who.
                "who"
                    if self.tokens[self.pos..]
                        .iter()
                        .find(|t| matches!(t.text.as_str(), "." | "?"))
                        .is_some_and(|t| t.text == ".") =>
                {
                    self.parse_subject_sentence()?
                }
                "is" | "does" | "what" | "who" => {
                    let item = self.parse_question()?;
                    self.expect("?")?;
                    self.program.items.push(item);
                }
                _ => self.parse_subject_sentence()?,
            }
        }
        Ok(())
    }

    // ------------------------------------------------------------------
    // Token plumbing
    // ------------------------------------------------------------------

    fn next(&mut self, wanted: &str) -> Result<String, String> {
        match self.tokens.get(self.pos) {
            Some(token) => {
                self.pos += 1;
                Ok(token.text.clone())
            }
            None => Err(format!("unexpected end of input, expected {wanted}")),
        }
    }

    fn expect(&mut self, text: &str) -> Result<(), String> {
        let token = self.next(&format!("'{text}'"))?;
        if token == text {
            Ok(())
        } else {
            Err(self.err_prev(&format!("expected '{text}', got '{token}'")))
        }
    }

    /// Function words are matched case-insensitively so sentences may
    /// start with `The`, `If`, etc.
    fn eat_word(&mut self, word: &str) -> bool {
        if let Some(token) = self.tokens.get(self.pos) {
            if token.text.eq_ignore_ascii_case(word) {
                self.pos += 1;
                return true;
            }
        }
        false
    }

    fn expect_word(&mut self, word: &str) -> Result<(), String> {
        if self.eat_word(word) {
            Ok(())
        } else {
            let got = self
                .tokens
                .get(self.pos)
                .map_or("end of input", |t| t.text.as_str());
            Err(self.err_here(&format!("expected '{word}', got '{got}'")))
        }
    }

    fn expect_article(&mut self) -> Result<(), String> {
        if self.eat_word("a") || self.eat_word("an") {
            Ok(())
        } else {
            let got = self
                .tokens
                .get(self.pos)
                .map_or("end of input", |t| t.text.as_str());
            Err(self.err_here(&format!("expected 'a' or 'an', got '{got}'")))
        }
    }

    fn line(&self, pos: usize) -> usize {
        self.tokens
            .get(pos.min(self.tokens.len().saturating_sub(1)))
            .map_or(0, |t| t.line)
    }

    fn err_prev(&self, message: &str) -> String {
        format!("line {}: {message}", self.line(self.pos.saturating_sub(1)))
    }

    fn err_here(&self, message: &str) -> String {
        format!("line {}: {message}", self.line(self.pos))
    }

    /// A lowercase lexicon word (kind or verb).
    fn word(&mut self, wanted: &str) -> Result<String, String> {
        let token = self.next(wanted)?;
        if token.chars().next().is_some_and(|c| c.is_ascii_lowercase()) {
            Ok(token)
        } else {
            Err(self.err_prev(&format!("expected {wanted}, got '{token}'")))
        }
    }

    /// `[the] <Name>` — returns the name's constant after checking the
    /// name is declared.
    fn name_ref(&mut self) -> Result<String, String> {
        self.eat_word("the");
        self.declared_name()
    }

    fn declared_name(&mut self) -> Result<String, String> {
        let token = self.next("a name")?;
        if !token.chars().next().is_some_and(|c| c.is_ascii_uppercase()) {
            return Err(self.err_prev(&format!("expected a capitalized name, got '{token}'")));
        }
        let constant = token.to_lowercase();
        if self.lexicon.name(&constant).is_none() {
            return Err(self.err_prev(&format!("unknown name '{token}'")));
        }
        Ok(constant)
    }

    fn kind(&mut self) -> Result<String, String> {
        let token = self.word("a kind")?;
        if self.lexicon.is_kind(&token) {
            Ok(token)
        } else {
            Err(self.err_prev(&format!("unknown kind '{token}'")))
        }
    }

    /// A declared relation in third-person-singular form.
    fn relation_3s(&mut self) -> Result<String, String> {
        let token = self.word("a relation verb")?;
        if self.lexicon.relation(&token).is_some() {
            Ok(token)
        } else {
            Err(self.err_prev(&format!("unknown relation '{token}'")))
        }
    }

    // ------------------------------------------------------------------
    // Statements
    // ------------------------------------------------------------------

    /// `A <kind> is a kind of <kind>.` declares a kind;
    /// `A <kind> can <verbinf> a <kind>.` declares a relation, keyed in
    /// the lexicon by its third-person form (infinitive + "s").
    fn parse_declaration(&mut self) -> Result<(), String> {
        self.expect_article()?;
        let word = self.word("a word to declare")?;
        if self.eat_word("is") {
            self.expect_article()?;
            self.expect_word("kind")?;
            self.expect_word("of")?;
            let parent = self.word("a kind")?;
            self.lexicon
                .define_kind(&word, &parent)
                .map_err(|e| self.err_prev(&e))?;
        } else if self.eat_word("can") {
            if !self.lexicon.is_kind(&word) {
                return Err(self.err_prev(&format!("unknown kind '{word}'")));
            }
            let infinitive = self.word("a verb")?;
            self.expect_article()?;
            let to = self.word("a kind")?;
            let verb3s = format!("{infinitive}s");
            self.lexicon
                .define_relation(&verb3s, &word, &to)
                .map_err(|e| self.err_prev(&e))?;
        } else {
            let got = self
                .tokens
                .get(self.pos)
                .map_or("end of input", |t| t.text.as_str());
            return Err(self.err_here(&format!(
                "expected 'is a kind of' or 'can <verb>', got '{got}'"
            )));
        }
        self.expect(".")
    }

    /// A sentence opening with a name: `[The] <Name> is a <kind>.`
    /// declares the name; `[The] <Name> <verb3s> [the] <Name>.` states a
    /// fact. Kind membership beyond the declaration is derived by rules,
    /// never asserted.
    fn parse_subject_sentence(&mut self) -> Result<(), String> {
        let article = self.eat_word("the");
        let token = self.next("a sentence")?;
        if !token.chars().next().is_some_and(|c| c.is_ascii_uppercase()) {
            return Err(self.err_prev(&format!(
                "a sentence starts with 'A', 'An', 'The', 'If', 'Is', 'Does', 'What', 'Who' \
                 or a capitalized name, got '{token}'"
            )));
        }
        if self.eat_word("is") {
            self.expect_article()?;
            let kind = self.word("a kind")?;
            if !self.lexicon.is_kind(&kind) {
                return Err(self.err_prev(&format!("unknown kind '{kind}'")));
            }
            self.lexicon
                .define_name(&token, &kind, article)
                .map_err(|e| self.err_prev(&e))?;
        } else {
            let constant = token.to_lowercase();
            if self.lexicon.name(&constant).is_none() {
                return Err(self.err_prev(&format!("unknown name '{token}'")));
            }
            let item = self.parse_fact(constant)?;
            self.program.items.push(item);
        }
        self.expect(".")
    }

    fn check_relation_arg(
        &self,
        verb: &str,
        kind: &str,
        position: &str,
        expected: &str,
    ) -> Result<(), String> {
        if self.lexicon.is_subkind(kind, expected) {
            Ok(())
        } else {
            Err(self.err_prev(&format!(
                "type error: the {position} of '{verb}' must be a {expected}, got a {kind}"
            )))
        }
    }

    fn relation_atom(
        &self,
        verb: String,
        subject: Arg,
        object: Arg,
        vars: &[String],
    ) -> Result<Atom, String> {
        let relation = self.lexicon.relation(&verb).expect("resolved verb");
        for (arg, position, expected) in [
            (&subject, "subject", &relation.from),
            (&object, "object", &relation.to),
        ] {
            let kind = match arg {
                Arg::Constant(c) => &self.lexicon.name(c).expect("declared name").kind,
                Arg::Var(i) => &vars[*i],
            };
            self.check_relation_arg(&verb, kind, position, expected)?;
        }
        Ok(Atom {
            pred: Pred::Relation(verb),
            args: vec![subject, object],
        })
    }

    fn parse_fact(&mut self, subject: String) -> Result<Item, String> {
        let verb = self.relation_3s()?;
        let object = self.name_ref()?;
        Ok(Item::Fact(self.relation_atom(
            verb,
            Arg::Constant(subject),
            Arg::Constant(object),
            &[],
        )?))
    }

    // Indefinite phrases introduce variables only in conditions. A
    // definite kind must identify one variable, even if labels exist.
    fn rule_arg(&mut self, scope: &mut RuleScope, introduce: bool) -> Result<Arg, String> {
        if self.eat_word("a") || self.eat_word("an") {
            if !introduce {
                return Err(self.err_prev("cannot introduce a variable in the then-part"));
            }
            let kind = self.kind()?;
            let index = scope.kinds.len();
            if self.eat_word("called") {
                let label = self.next("a variable label")?;
                if !label.starts_with(|c: char| c.is_ascii_uppercase()) {
                    return Err(self.err_prev("expected a capitalized variable label"));
                }
                let key = label.to_lowercase();
                if self.lexicon.name(&key).is_some() || matches!(key.as_str(), "a" | "an" | "the") {
                    return Err(self.err_prev(&format!(
                        "variable label '{label}' conflicts with a name or article"
                    )));
                }
                if scope.labels.insert(label.clone(), index).is_some() {
                    return Err(self.err_prev(&format!("duplicate variable label '{label}'")));
                }
            }
            scope.kinds.push(kind);
            return Ok(Arg::Var(index));
        }
        if self.eat_word("the") {
            if self
                .tokens
                .get(self.pos)
                .is_some_and(|t| t.text.starts_with(|c: char| c.is_ascii_lowercase()))
            {
                let kind = self.kind()?;
                let mut matches = scope.kinds.iter().enumerate().filter(|(_, k)| **k == kind);
                let Some((index, _)) = matches.next() else {
                    return Err(self.err_prev(&format!(
                        "'the {kind}' does not refer to anything in the if-part"
                    )));
                };
                if matches.next().is_some() {
                    return Err(self.err_prev(&format!(
                        "ambiguous reference 'the {kind}', use a variable label"
                    )));
                }
                return Ok(Arg::Var(index));
            }
        } else if let Some(index) = self
            .tokens
            .get(self.pos)
            .and_then(|t| scope.labels.get(&t.text))
        {
            self.pos += 1;
            return Ok(Arg::Var(*index));
        }
        self.declared_name().map(Arg::Constant)
    }

    fn rule_atom(&mut self, scope: &mut RuleScope, introduce: bool) -> Result<Atom, String> {
        let subject = self.rule_arg(scope, introduce)?;
        if self.eat_word("is") {
            self.expect_article()?;
            return Ok(Atom {
                pred: Pred::Kind(self.kind()?),
                args: vec![subject],
            });
        }
        let verb = self.relation_3s()?;
        let object = self.rule_arg(scope, introduce)?;
        self.relation_atom(verb, subject, object, &scope.kinds)
    }

    fn parse_rule(&mut self) -> Result<Item, String> {
        self.expect_word("if")?;
        let mut scope = RuleScope::default();
        let mut body = vec![self.rule_atom(&mut scope, true)?];
        while self.eat_word("and") {
            body.push(self.rule_atom(&mut scope, true)?);
        }
        self.expect(",")?;
        self.expect_word("then")?;
        let head = self.rule_atom(&mut scope, false)?;
        Ok(Item::Rule(Rule {
            vars: scope.kinds,
            body,
            head,
        }))
    }

    fn infinitive(&mut self) -> Result<String, String> {
        let word = self.word("a relation verb")?;
        self.lexicon
            .infinitive(&word)
            .map(str::to_string)
            .ok_or_else(|| {
                self.err_prev(&format!(
                    "unknown relation '{word}' (questions use the infinitive: 'orbit')"
                ))
            })
    }

    fn parse_question(&mut self) -> Result<Item, String> {
        if self.eat_word("does") {
            let subject = self.name_ref()?;
            let verb = self.infinitive()?;
            let object = self.name_ref()?;
            Ok(Item::Question(Question::YesNo(self.relation_atom(
                verb,
                Arg::Constant(subject),
                Arg::Constant(object),
                &[],
            )?)))
        } else if self.eat_word("is") {
            if self.starts_expression() {
                return self.comparison();
            }
            let subject = self.name_ref()?;
            self.expect_article()?;
            let kind = self.kind()?;
            Ok(Item::Question(Question::YesNo(Atom {
                pred: Pred::Kind(kind),
                args: vec![Arg::Constant(subject)],
            })))
        } else if self.eat_word("what") || self.eat_word("who") {
            let what = self.tokens[self.pos - 1].text.eq_ignore_ascii_case("what");
            let atom = if self.eat_word("is") {
                let membership = self.tokens.get(self.pos).is_some_and(|t| {
                    t.text.eq_ignore_ascii_case("a") || t.text.eq_ignore_ascii_case("an")
                }) && self
                    .tokens
                    .get(self.pos + 1)
                    .is_some_and(|t| t.text.starts_with(|c: char| c.is_ascii_lowercase()));
                if what && !membership {
                    return Ok(Item::Question(Question::Calculate(self.expression(&[])?)));
                }
                self.expect_article()?;
                Atom {
                    pred: Pred::Kind(self.kind()?),
                    args: vec![Arg::Var(0)],
                }
            } else if self.eat_word("does") {
                let subject = self.name_ref()?;
                let verb = self.infinitive()?;
                let relation = self.lexicon.relation(&verb).unwrap();
                self.relation_atom(
                    verb,
                    Arg::Constant(subject),
                    Arg::Var(0),
                    std::slice::from_ref(&relation.to),
                )?
            } else {
                let verb = self.relation_3s()?;
                let object = self.name_ref()?;
                let relation = self.lexicon.relation(&verb).unwrap();
                self.relation_atom(
                    verb,
                    Arg::Var(0),
                    Arg::Constant(object),
                    std::slice::from_ref(&relation.from),
                )?
            };
            Ok(Item::Question(Question::Which(atom)))
        } else {
            let got = self
                .tokens
                .get(self.pos)
                .map_or("end of input", |t| t.text.as_str());
            Err(self.err_here(&format!(
                "expected 'does', 'is', 'what' or 'who', got '{got}'"
            )))
        }
    }
}

#[cfg(test)]
mod tests {
    use super::parse;

    #[test]
    fn rule_scope_and_signatures_are_checked() {
        let declarations = "A person is a kind of thing.
A city is a kind of thing.
A person can know a person.
A person can visit a city.
Ada is a person.
";
        for (sentence, expected) in [
            ("If a person called X knows a person called X, then X knows X.", "duplicate variable"),
            ("If a person called Ada knows Ada, then Ada knows Ada.", "conflicts"),
            ("If a person called X knows Ada, then X knows a person.", "then-part"),
            ("If a person called X knows Ada, then X knows Y.", "unknown name 'Y'"),
            ("If a person called X knows Ada, then X visits X.", "type error"),
            ("If a person called X knows Ada and X visits a person, then X knows X.", "type error"),
            ("If a person called X knows Ada, then X knows Ada.\nIf Ada knows X, then Ada knows Ada.", "unknown name 'X'"),
            ("What does Ada knows?", "infinitive"),
        ] {
            let err = parse(&format!("{declarations}{sentence}")).unwrap_err();
            assert!(err.contains(expected), "{sentence}: {err}");
        }
    }
}
