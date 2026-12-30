//! Positive Datalog with semi-naive fixed-point evaluation. Each join is
//! compiled to ordinary LAM clauses and resumed one solution at a time.
mod parser;
use lam_core::machine::Program;
use lam_ir::{Call, Clause, Goal, Instruction, Module, Term};
type Relations = lam_runtime::Tables<Row, (usize, usize)>;
use std::collections::HashMap;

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

    fn join(
        tables: &Relations,
        body: &[Call],
        delta: Option<usize>,
        projection: &[Term],
        mut accept: impl FnMut(Row),
    ) -> Result<(), String> {
        let mut m = Module::default();
        let mut sizes = HashMap::new();
        let mut views = HashMap::new();
        let mut goals = body.to_vec();
        for (i, call) in goals.iter_mut().enumerate() {
            let rows = if let Some(changed) = delta {
                let view = tables.input(&call.relation, i, changed);
                // The parser excludes '$' from relation names.
                if i == changed {
                    call.relation.insert_str(0, "$new$");
                }
                if i < changed {
                    call.relation.insert_str(0, "$old$");
                }
                view
            } else {
                tables.rows(&call.relation)
            };
            if rows.is_empty() {
                return Ok(());
            }
            if sizes.insert(call.relation.clone(), rows.len()).is_some() {
                continue;
            }
            views.insert(call.relation.clone(), rows);
            for row in rows {
                m.clauses.push(Clause {
                    head: Call {
                        relation: call.relation.clone(),
                        args: row.clone().into(),
                    },
                    locals: 0,
                    goals: vec![],
                    needs_frame: false,
                    source: None,
                });
            }
        }
        // Compute evidence only when there is a choice of probes. Cache
        // it for this frozen view, never across insertions or rounds.
        let mut keys = HashMap::new();
        let plan = lam_optimizer::plan_with_keys(&goals, &sizes, |name, column| {
            if goals.len() < 2 {
                return false;
            }
            *keys.entry((name.to_owned(), column)).or_insert_with(|| {
                let mut seen = std::collections::HashSet::new();
                views[name].iter().all(|row| seen.insert(&row[column]))
            })
        })?;
        for probe in plan {
            m.entry.push(Goal::Invoke(goals[probe.position].clone()));
        }
        // Only variables need machine outputs. Head constants are immutable.
        let mut outputs = Vec::new();
        let mut slots = HashMap::new();
        let columns: Vec<_> = projection
            .iter()
            .map(|term| match term {
                Term::Var(id) => Some(*slots.entry(*id).or_insert_with(|| {
                    outputs.push(*id);
                    outputs.len() - 1
                })),
                _ => None,
            })
            .collect();
        m.entry.push(Goal::Block(
            outputs
                .iter()
                .enumerate()
                .map(|(register, &var_id)| Instruction::PutVar {
                    register,
                    var_id,
                    name: String::new(),
                })
                .collect(),
        ));
        let program: Program<()> = lam_compiler::load(m);
        for result in program.answers(outputs.len()) {
            let values = result.map_err(|e| e.to_string())?;
            // Outputs were allocated in order of first occurrence.
            // Equal widths prove there are no constants or repeats.
            if outputs.len() == projection.len() {
                accept(values);
                continue;
            }
            accept(
                projection
                    .iter()
                    .zip(&columns)
                    .map(|(term, column)| match column {
                        Some(index) => values[*index].clone(),
                        None => term.clone(),
                    })
                    .collect(),
            );
        }
        Ok(())
    }

    /// Freeze all inputs for a round. At least one body relation must have
    /// changed since the previous round. New answers become visible together.
    pub fn saturate(&mut self) -> Result<(), String> {
        let rules = &self.rules;
        self.tables.saturate(|tables, &(index, position), emit| {
            let rule = &rules[index];
            Self::join(tables, &rule.body, Some(position), &rule.head.args, emit)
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
            Self::join(&self.tables, body, None, &vars, |row| {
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
