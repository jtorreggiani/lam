//! Compile a frozen set join to ordinary LAM clauses, then project its answers.
use super::{Relations, Row};
use lam_core::machine::Program;
use lam_ir::{Call, Clause, Goal, Instruction, Module, Term};
use std::collections::HashMap;

fn plan_join(
    tables: &Relations,
    body: &[Call],
    delta: Option<usize>,
) -> Result<Option<Module>, String> {
    let mut module = Module::default();
    let mut sizes = HashMap::new();
    let mut goals = body.to_vec();
    let mut inputs = Vec::new();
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
            return Ok(None);
        }
        if sizes.insert(call.relation.clone(), rows.len()).is_some() {
            continue;
        }
        inputs.push((i, rows));
    }
    // A single empty input makes the conjunction empty. Only build
    // fact clauses once every input has passed that check.
    let mut views = HashMap::new();
    for (position, rows) in inputs {
        let relation = &goals[position].relation;
        views.insert(relation.as_str(), rows);
        for row in rows {
            module.clauses.push(Clause {
                head: Call {
                    relation: relation.clone(),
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
        module
            .entry
            .push(Goal::Invoke(goals[probe.position].clone()));
    }
    Ok(Some(module))
}

pub(super) fn join(
    tables: &Relations,
    body: &[Call],
    delta: Option<usize>,
    projection: &[Term],
    mut accept: impl FnMut(Row),
) -> Result<(), String> {
    let Some(mut module) = plan_join(tables, body, delta)? else {
        return Ok(());
    };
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
    module.entry.push(Goal::Block(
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
    let program: Program<()> = lam_compiler::load(module);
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
