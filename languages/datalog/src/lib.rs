//! Positive Datalog with semi-naive fixed-point evaluation. Each join is
//! compiled to ordinary LAM clauses and resumed one solution at a time.
mod join;
mod parser;

use join::join;
use lam_ir::{Call, Term};

type Relations = lam_runtime::Tables<Row, (usize, usize)>;

type Row = Vec<Term>;
struct Rule {
    head: Call,
    body: Vec<Call>,
}

#[derive(Default)]
pub struct Database {
    tables: Relations,
    rules: Vec<Rule>,
    queries: Vec<(Vec<Call>, Vec<String>)>,
}

impl Database {
    pub fn parse(source: &str) -> Result<Self, String> {
        parser::parse(source)
    }

    /// Stage additional facts without recomputing the old closure.
    pub fn insert(&mut self, source: &str) -> Result<(), String> {
        let other = Self::parse(source)?;
        if !other.rules.is_empty() || !other.queries.is_empty() {
            return Err("expected only ground facts".into());
        }
        for (key, rows) in other.tables.into_rows() {
            for row in rows {
                self.tables.insert(key.clone(), row);
            }
        }
        Ok(())
    }

    pub fn rows(&self, relation: &str) -> &[Row] {
        self.tables.rows(relation)
    }

    /// Freeze all inputs for a round. At least one body relation must have
    /// changed since the previous round. New answers become visible together.
    pub fn saturate(&mut self) -> Result<(), String> {
        let rules = &self.rules;
        self.tables.saturate(|tables, &(index, position), emit| {
            let rule = &rules[index];
            join(tables, &rule.body, Some(position), &rule.head.args, emit)
        })
    }

    pub fn evaluate(&mut self) -> Result<Vec<Vec<String>>, String> {
        self.saturate()?;
        let mut results = vec![];
        for (body, names) in &self.queries {
            let vars: Vec<_> = names
                .iter()
                .enumerate()
                .filter(|(_, n)| *n != "_")
                .map(|(i, _)| Term::Var(i))
                .collect();
            let mut lines = std::collections::BTreeSet::new();
            join(&self.tables, body, None, &vars, |row| {
                let line = if row.is_empty() {
                    "true".to_string()
                } else {
                    names
                        .iter()
                        .filter(|n| *n != "_")
                        .zip(row)
                        .map(|(name, value)| format!("{name} = {value}"))
                        .collect::<Vec<_>>()
                        .join(", ")
                };
                lines.insert(format!("{line}."));
            })?;
            if lines.is_empty() {
                lines.insert("false.".into());
            }
            results.push(lines.into_iter().collect());
        }
        Ok(results)
    }
}
