//! A frozen relation is a run of clauses with zero locals and no body.
//! Stream its registrations and heads directly from the same immutable
//! rows. The general loader can replay the exact same instruction sequence.
use super::{goals, width, Goal, InstructionSource, I};
use lam_ir::Term;
use std::{iter::once, rc::Rc};

/// One named group of ground facts, in clause order.
pub struct Facts<'a> {
    pub relation: String,
    pub rows: &'a [Rc<[Term]>],
}

pub(super) struct FactSource<'a> {
    pub groups: &'a [Facts<'a>],
    pub entry: &'a [Goal],
}

impl FactSource<'_> {
    fn count(&self) -> usize {
        self.groups.iter().map(|group| group.rows.len()).sum()
    }

    fn stream(&self) -> impl Iterator<Item = I> + '_ {
        // One registration per row, then entry and Halt. Each fact
        // occupies exactly two instructions, including its return.
        let first = self.count() + width(self.entry) + 1;
        let registrations = self
            .groups
            .iter()
            .flat_map(|group| std::iter::repeat_n(group.relation.as_str(), group.rows.len()))
            .enumerate()
            .map(move |(i, name)| I::AssertClause {
                predicate: name.to_owned(),
                address: first + 2 * i,
            });
        let bodies = self
            .groups
            .iter()
            .flat_map(|group| group.rows)
            .flat_map(|row| {
                [
                    I::ClauseHead {
                        nvars: 0,
                        patterns: Rc::clone(row),
                    },
                    I::Proceed,
                ]
            });
        registrations
            .chain(goals(self.entry, false))
            .chain(once(I::Halt))
            .chain(bodies)
    }
}

impl InstructionSource for FactSource<'_> {
    fn instruction_count(&self) -> usize {
        3 * self.count() + width(self.entry) + 1
    }

    fn instructions(&self) -> impl Iterator<Item = impl std::borrow::Borrow<I>> {
        self.stream()
    }

    fn into_instructions(self) -> Vec<I> {
        self.stream().collect()
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{assemble, load_facts};
    use lam_ir::{Call, Clause, Module};

    #[test]
    fn replay_matches_standard_assembly_and_both_layouts() {
        for atom in ["ink", "pi"] {
            let rows: Vec<Rc<[Term]>> = [atom, "paper", atom]
                .map(|s| Rc::from([Term::str(s)]))
                .into();
            let groups = [
                Facts {
                    relation: "stock/1".into(),
                    rows: &rows[..2],
                },
                Facts {
                    relation: "empty/0".into(),
                    rows: &[],
                },
                Facts {
                    relation: "stock/1".into(),
                    rows: &rows[2..],
                },
            ];
            let query = || {
                vec![
                    Goal::Invoke(Call {
                        relation: "stock/1".into(),
                        args: Rc::from([Term::Var(0)]),
                    }),
                    Goal::Block(vec![I::PutVar {
                        register: 0,
                        var_id: 0,
                        name: String::new(),
                    }]),
                ]
            };
            let entry = query();
            let source = FactSource {
                groups: &groups,
                entry: &entry,
            };
            let (expected, _) = assemble(Module {
                entry: query(),
                clauses: rows
                    .iter()
                    .map(|args| Clause {
                        head: Call {
                            relation: "stock/1".into(),
                            args: Rc::clone(args),
                        },
                        locals: 0,
                        goals: vec![],
                        needs_frame: false,
                        source: None,
                    })
                    .collect(),
            });
            assert_eq!(source.instruction_count(), expected.len());
            assert_eq!(source.stream().collect::<Vec<_>>(), expected);
            assert_eq!(source.into_instructions(), expected);
            let program = load_facts::<()>(&groups, &entry);
            // The loader keeps pi on the general numeric path.
            assert_eq!(program.is_lowered(), atom != "pi");
            let answers = program.answers(1).collect::<Result<Vec<_>, _>>().unwrap();
            assert_eq!(
                answers,
                rows.iter().map(|row| row.to_vec()).collect::<Vec<_>>()
            );
        }
    }
}
