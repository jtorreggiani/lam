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
//!   If a <kind> <verb3s> a <kind>, then the <kind> <verb3s> the <kind>.
//!   Does [the] <Name> <verbinf> [the] <Name>?
//!   Is [the] <Name> a <kind>?
//!   What <verb3s> [the] <Name>?
//!
//! Sentences starting with `a`/`an` declare, `if` states a rule,
//! `is`/`does`/`what` ask, and a name states a fact — except `is a`
//! after the name, which declares the name's kind. `#` starts a comment
//! running to end of line. Every sentence is type-checked against the
//! lexicon as it is parsed, so a program that parses is well-typed.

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
                    if c.is_ascii_alphabetic() || c == '_' {
                        word.push(c);
                        chars.next();
                    } else {
                        break;
                    }
                }
                tokens.push(Token { text: word, line });
            } else if matches!(c, '.' | ':' | '?' | ',') {
                chars.next();
                tokens.push(Token { text: c.to_string(), line });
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
    };
    parser.run()?;
    Ok((parser.program, parser.lexicon))
}

struct Parser {
    tokens: Vec<Token>,
    pos: usize,
    lexicon: Lexicon,
    program: Program,
}

impl Parser {
    fn run(&mut self) -> Result<(), String> {
        while self.pos < self.tokens.len() {
            let first = self.tokens[self.pos].text.to_lowercase();
            match first.as_str() {
                "a" | "an" => self.parse_declaration()?,
                "if" => {
                    let item = self.parse_rule()?;
                    self.expect(".")?;
                    self.program.items.push(item);
                }
                "is" | "does" | "what" => {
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
            let got = self.tokens.get(self.pos).map_or("end of input", |t| t.text.as_str());
            Err(self.err_here(&format!("expected '{word}', got '{got}'")))
        }
    }

    fn expect_article(&mut self) -> Result<(), String> {
        if self.eat_word("a") || self.eat_word("an") {
            Ok(())
        } else {
            let got = self.tokens.get(self.pos).map_or("end of input", |t| t.text.as_str());
            Err(self.err_here(&format!("expected 'a' or 'an', got '{got}'")))
        }
    }

    fn line(&self, pos: usize) -> usize {
        self.tokens.get(pos.min(self.tokens.len().saturating_sub(1))).map_or(0, |t| t.line)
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
            self.lexicon.define_kind(&word, &parent).map_err(|e| self.err_prev(&e))?;
        } else if self.eat_word("can") {
            if !self.lexicon.is_kind(&word) {
                return Err(self.err_prev(&format!("unknown kind '{word}'")));
            }
            let infinitive = self.word("a verb")?;
            self.expect_article()?;
            let to = self.word("a kind")?;
            let verb3s = format!("{infinitive}s");
            self.lexicon.define_relation(&verb3s, &word, &to).map_err(|e| self.err_prev(&e))?;
        } else {
            let got = self.tokens.get(self.pos).map_or("end of input", |t| t.text.as_str());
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
                "a sentence starts with 'A', 'An', 'The', 'If', 'Is', 'Does', 'What' \
                 or a capitalized name, got '{token}'"
            )));
        }
        if self.eat_word("is") {
            self.expect_article()?;
            let kind = self.word("a kind")?;
            if !self.lexicon.is_kind(&kind) {
                return Err(self.err_prev(&format!("unknown kind '{kind}'")));
            }
            self.lexicon.define_name(&token, &kind, article).map_err(|e| self.err_prev(&e))?;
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

    fn parse_fact(&mut self, subject: String) -> Result<Item, String> {
        let verb = self.relation_3s()?;
        let object = self.name_ref()?;
        let relation = self.lexicon.relation(&verb).expect("checked by relation_3s");
        let (from, to) = (relation.from.clone(), relation.to.clone());
        let subject_kind = self.lexicon.name(&subject).expect("checked by name_ref").kind.clone();
        let object_kind = self.lexicon.name(&object).expect("checked by name_ref").kind.clone();
        self.check_relation_arg(&verb, &subject_kind, "subject", &from)?;
        self.check_relation_arg(&verb, &object_kind, "object", &to)?;
        Ok(Item::Fact(Atom {
            pred: Pred::Relation(verb),
            args: vec![Arg::Constant(subject), Arg::Constant(object)],
        }))
    }

    fn parse_rule(&mut self) -> Result<Item, String> {
        self.expect_word("if")?;
        self.expect_article()?;
        let kind0 = self.kind()?;
        let verb = self.relation_3s()?;
        self.expect_article()?;
        let kind1 = self.kind()?;
        let relation = self.lexicon.relation(&verb).expect("checked by relation_3s");
        let (from, to) = (relation.from.clone(), relation.to.clone());
        self.check_relation_arg(&verb, &kind0, "subject", &from)?;
        self.check_relation_arg(&verb, &kind1, "object", &to)?;
        if kind0 == kind1 {
            return Err(self.err_prev(&format!(
                "ambiguous reference: both things in the rule are a {kind0}; \
                 v0 cannot tell 'the {kind0}' apart"
            )));
        }
        self.expect(",")?;
        self.expect_word("then")?;

        let resolve = |parser: &Parser, kind: &str| -> Result<usize, String> {
            if kind == kind0 {
                Ok(0)
            } else if kind == kind1 {
                Ok(1)
            } else {
                Err(parser.err_prev(&format!(
                    "'the {kind}' does not refer to anything in the if-part"
                )))
            }
        };

        self.expect_word("the")?;
        let ref0 = self.kind()?;
        let subject = resolve(self, &ref0)?;
        let head = if self.eat_word("is") {
            self.expect_article()?;
            let kind = self.kind()?;
            Atom { pred: Pred::Kind(kind), args: vec![Arg::Var(subject)] }
        } else {
            let head_verb = self.relation_3s()?;
            self.expect_word("the")?;
            let ref1 = self.kind()?;
            let object = resolve(self, &ref1)?;
            let relation = self.lexicon.relation(&head_verb).expect("checked by relation_3s");
            let (from, to) = (relation.from.clone(), relation.to.clone());
            let kinds = [&kind0, &kind1];
            self.check_relation_arg(&head_verb, kinds[subject], "subject", &from)?;
            self.check_relation_arg(&head_verb, kinds[object], "object", &to)?;
            Atom {
                pred: Pred::Relation(head_verb),
                args: vec![Arg::Var(subject), Arg::Var(object)],
            }
        };
        Ok(Item::Rule(Rule {
            vars: vec![kind0, kind1],
            body: Atom {
                pred: Pred::Relation(verb),
                args: vec![Arg::Var(0), Arg::Var(1)],
            },
            head,
        }))
    }

    fn parse_question(&mut self) -> Result<Item, String> {
        if self.eat_word("does") {
            let subject = self.name_ref()?;
            let infinitive = self.word("a relation verb")?;
            let Some(verb) = self.lexicon.infinitive(&infinitive).map(str::to_string) else {
                return Err(self.err_prev(&format!(
                    "unknown relation '{infinitive}' (questions use the infinitive: 'orbit')"
                )));
            };
            let object = self.name_ref()?;
            let relation = self.lexicon.relation(&verb).expect("infinitive resolved");
            let (from, to) = (relation.from.clone(), relation.to.clone());
            let subject_kind = self.lexicon.name(&subject).expect("checked").kind.clone();
            let object_kind = self.lexicon.name(&object).expect("checked").kind.clone();
            self.check_relation_arg(&verb, &subject_kind, "subject", &from)?;
            self.check_relation_arg(&verb, &object_kind, "object", &to)?;
            Ok(Item::Question(Question::YesNo(Atom {
                pred: Pred::Relation(verb),
                args: vec![Arg::Constant(subject), Arg::Constant(object)],
            })))
        } else if self.eat_word("is") {
            let subject = self.name_ref()?;
            self.expect_article()?;
            let kind = self.kind()?;
            Ok(Item::Question(Question::YesNo(Atom {
                pred: Pred::Kind(kind),
                args: vec![Arg::Constant(subject)],
            })))
        } else if self.eat_word("what") {
            let verb = self.relation_3s()?;
            let object = self.name_ref()?;
            let relation = self.lexicon.relation(&verb).expect("checked by relation_3s");
            let to = relation.to.clone();
            let object_kind = self.lexicon.name(&object).expect("checked").kind.clone();
            self.check_relation_arg(&verb, &object_kind, "object", &to)?;
            Ok(Item::Question(Question::Which(Atom {
                pred: Pred::Relation(verb),
                args: vec![Arg::Var(0), Arg::Constant(object)],
            })))
        } else {
            let got = self.tokens.get(self.pos).map_or("end of input", |t| t.text.as_str());
            Err(self.err_here(&format!("expected 'does', 'is' or 'what', got '{got}'")))
        }
    }
}
