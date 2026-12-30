//! Positive, function-free Datalog. Variables are local to a rule or query.
use super::{Call, Database, Rule, Term};
use std::collections::HashSet;

struct Parser<'a> {
    rest: &'a str,
    vars: Vec<String>,
}

impl<'a> Parser<'a> {
    fn skip(&mut self) {
        loop {
            self.rest = self.rest.trim_start();
            if !self.rest.starts_with('%') {
                break;
            }
            self.rest = self.rest.split_once('\n').map_or("", |(_, s)| s);
        }
    }
    fn take(&mut self, s: &str) -> bool {
        self.skip();
        if let Some(t) = self.rest.strip_prefix(s) {
            self.rest = t;
            true
        } else {
            false
        }
    }
    fn expect(&mut self, s: &str) -> Result<(), String> {
        if self.take(s) {
            Ok(())
        } else {
            Err(format!(
                "expected {s} near {:?}",
                self.rest.chars().take(30).collect::<String>()
            ))
        }
    }
    fn word(&mut self) -> Result<&'a str, String> {
        self.skip();
        let n = self
            .rest
            .bytes()
            .take_while(|c| c.is_ascii_alphanumeric() || *c == b'_')
            .count();
        if n == 0 {
            return Err("expected an identifier or integer".into());
        }
        let (word, rest) = self.rest.split_at(n);
        self.rest = rest;
        Ok(word)
    }
    fn term(&mut self) -> Result<Term, String> {
        let negative = self.take("-");
        let word = self.word()?;
        if negative || word.as_bytes()[0].is_ascii_digit() {
            let n = word
                .parse::<i64>()
                .map_err(|_| format!("invalid integer {word}"))?;
            return lam_core::arithmetic::checked_integer(if negative { -n } else { n })
                .map(Term::Const)
                .map_err(|e| e.to_string());
        }
        if word.as_bytes()[0].is_ascii_lowercase() {
            return Ok(Term::str(word));
        }
        let index = if word == "_" {
            None
        } else {
            self.vars.iter().position(|n| n == word)
        };
        Ok(Term::Var(index.unwrap_or_else(|| {
            self.vars.push(word.to_owned());
            self.vars.len() - 1
        })))
    }
    fn atom(&mut self) -> Result<Call, String> {
        let name = self.word()?;
        if !name.as_bytes()[0].is_ascii_lowercase() {
            return Err("expected lowercase relation name".into());
        }
        let mut args = vec![];
        if self.take("(") {
            loop {
                args.push(self.term()?);
                if !self.take(",") {
                    break;
                }
            }
            self.expect(")")?;
        }
        Ok(Call {
            relation: format!("{name}/{}", args.len()),
            args: args.into(),
        })
    }
    fn goals(&mut self) -> Result<Vec<Call>, String> {
        let mut calls = vec![self.atom()?];
        while self.take(",") {
            calls.push(self.atom()?);
        }
        self.expect(".")?;
        Ok(calls)
    }
}

pub(super) fn parse(source: &str) -> Result<Database, String> {
    let mut p = Parser {
        rest: source,
        vars: vec![],
    };
    let mut db = Database::default();
    loop {
        p.skip();
        if p.rest.is_empty() {
            return Ok(db);
        }
        p.vars.clear();
        if p.take("?-") {
            let calls = p.goals()?;
            db.queries.push((calls, p.vars.clone()));
            continue;
        }
        let head = p.atom()?;
        if p.take(":-") {
            let body = p.goals()?;
            let bound: HashSet<_> = body.iter().flat_map(|g| g.args.iter()).collect();
            if head
                .args
                .iter()
                .any(|t| matches!(t, Term::Var(_)) && !bound.contains(t))
            {
                return Err(format!("unsafe head variable in {}", head.relation));
            }
            for (i, call) in body.iter().enumerate() {
                db.tables.watch(
                    call.relation.clone(),
                    head.relation.clone(),
                    (db.rules.len(), i),
                )?;
            }
            db.rules.push(Rule { head, body });
        } else {
            p.expect(".")?;
            if !p.vars.is_empty() {
                return Err("facts must be ground".into());
            }
            db.tables.insert(head.relation, head.args.to_vec());
        }
    }
}
