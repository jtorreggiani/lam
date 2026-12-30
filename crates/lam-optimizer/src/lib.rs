//! Analyses over shared logic IR.
use lam_ir::{Call, Clause, Term};
use std::collections::{HashMap, HashSet};

/// Only established local destinations with no frame-sensitive alternatives
/// may replace a return. Opaque blocks are never inspected or rearranged.
pub fn tail_targets(clauses: &[Clause]) -> HashSet<&str> {
    let mut targets = HashSet::new();
    for clause in clauses {
        targets.insert(clause.head.relation.as_str());
    }
    for clause in clauses.iter().filter(|c| c.needs_frame) {
        targets.remove(clause.head.relation.as_str());
    }
    targets
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Mode {
    Ground,
    Fresh,
    Shared,
}

#[derive(Debug)]
pub struct Probe {
    pub position: usize,
    pub modes: Vec<Mode>,
    /// At most one tuple can match this probe.
    pub semidet: bool,
}

fn modes(call: &Call, bound: &HashSet<usize>) -> Vec<Mode> {
    let mut seen = HashSet::new();
    call.args
        .iter()
        .map(|t| match t {
            Term::Var(v) if bound.contains(v) => Mode::Ground,
            Term::Var(v) if seen.insert(*v) => Mode::Fresh,
            Term::Var(_) => Mode::Shared,
            _ => Mode::Ground,
        })
        .collect()
}

/// Only for pure conjunctions over flat ground sets. Each successful probe
/// grounds every argument. Prefer semideterministic probes, then bound columns,
/// then smaller relations. Source order breaks equal costs.
pub fn plan_set_join(
    calls: &[Call],
    sizes: &HashMap<String, usize>,
) -> Result<Vec<Probe>, &'static str> {
    plan_with_keys(calls, sizes, |_, _| false)
}

/// The evidence callback must prove a column unique in the current
/// snapshot. A bound value in such a column determines the entire row.
pub fn plan_with_keys(
    calls: &[Call],
    sizes: &HashMap<String, usize>,
    mut unique: impl FnMut(&str, usize) -> bool,
) -> Result<Vec<Probe>, &'static str> {
    if calls
        .iter()
        .flat_map(|c| c.args.iter())
        .any(|t| !matches!(t, Term::Var(_) | Term::Const(_) | Term::Str(_)))
    {
        return Err("set joins require flat arguments");
    }
    let mut bound = HashSet::new();
    let mut remaining: Vec<_> = (0..calls.len()).collect();
    let mut plan = Vec::new();
    while !remaining.is_empty() {
        let (index, probe) = remaining
            .iter()
            .enumerate()
            .map(|(i, &position)| {
                let modes = modes(&calls[position], &bound);
                let name = &calls[position].relation;
                let semidet = modes.iter().all(|m| *m == Mode::Ground)
                    || sizes.get(name).is_some_and(|n| *n <= 1)
                    || modes
                        .iter()
                        .enumerate()
                        .any(|(column, mode)| *mode == Mode::Ground && unique(name, column));
                (
                    i,
                    Probe {
                        position,
                        modes,
                        semidet,
                    },
                )
            })
            .min_by_key(|(_, p)| {
                (
                    !p.semidet,
                    std::cmp::Reverse(p.modes.iter().filter(|m| **m == Mode::Ground).count()),
                    sizes
                        .get(&calls[p.position].relation)
                        .copied()
                        .unwrap_or(usize::MAX),
                )
            })
            .unwrap();
        remaining.remove(index);
        for arg in calls[probe.position].args.iter() {
            if let Term::Var(id) = arg {
                bound.insert(*id);
            }
        }
        plan.push(probe);
    }
    Ok(plan)
}
