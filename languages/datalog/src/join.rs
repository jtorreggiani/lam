//! Compile a frozen set join to ordinary LAM clauses, then project its answers.
use super::Relations;
use lam_compiler::Facts;
use lam_core::machine::Program;
use lam_ir::{Call, Goal, Instruction, Term};
use std::collections::HashMap;

struct Join<'a> {
    groups: Vec<Facts<'a>>,
    entry: Vec<Goal>,
}

fn plan_join<'a>(
    tables: &'a Relations,
    body: &[Call],
    delta: Option<usize>,
) -> Result<Option<Join<'a>>, String> {
    let mut sizes = HashMap::new();
    let mut goals = body.to_vec();
    let mut groups = Vec::new();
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
        groups.push(Facts {
            relation: call.relation.clone(),
            rows,
        });
    }
    let views: HashMap<_, _> = groups
        .iter()
        .map(|group| (group.relation.as_str(), group.rows))
        .collect();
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
    let entry = plan
        .into_iter()
        .map(|probe| Goal::Invoke(goals[probe.position].clone()))
        .collect();
    Ok(Some(Join { groups, entry }))
}

pub(super) fn join(
    tables: &Relations,
    body: &[Call],
    delta: Option<usize>,
    projection: &[Term],
    mut accept: impl FnMut(Vec<Term>),
) -> Result<(), String> {
    let Some(mut join) = plan_join(tables, body, delta)? else {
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
    join.entry.push(Goal::Block(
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
    let program: Program<()> = lam_compiler::load_facts(&join.groups, &join.entry);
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
