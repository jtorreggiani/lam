//! The assembler and loader consume the same ordered instruction stream.
use lam_core::machine::{host::Host, InstructionSource, Program};
use lam_ir::{Goal, Instruction as I, Module};
use std::{collections::HashMap, iter::once};

pub type Image = (Vec<I>, HashMap<String, Vec<usize>>);

struct Layout {
    address: usize,
    tail: bool,
}

fn width(goals: &[Goal]) -> usize {
    goals
        .iter()
        .map(|g| match g {
            Goal::Block(block) => block.len(),
            Goal::Invoke(_) => 1,
        })
        .sum()
}

fn layout(module: &Module) -> (Vec<Layout>, usize) {
    let targets = lam_optimizer::tail_targets(&module.clauses);
    let preamble: usize = module
        .clauses
        .iter()
        .map(|c| 1 + usize::from(c.source.is_some()))
        .sum();
    let mut pc = preamble + width(&module.entry) + 1;
    let clauses = module
        .clauses
        .iter()
        .map(|c| {
            let address = pc;
            let tail = match c.goals.last() {
                Some(Goal::Invoke(call)) => targets.contains(call.relation.as_str()),
                _ => false,
            };
            pc += 1 + width(&c.goals) + usize::from(!tail);
            Layout { address, tail }
        })
        .collect();
    (clauses, pc)
}

fn goals(goals: &[Goal], tail: bool) -> impl Iterator<Item = I> + Clone + '_ {
    goals.iter().enumerate().flat_map(move |(i, g)| {
        let call = match g {
            Goal::Block(block) => return block.iter().cloned().chain(None),
            Goal::Invoke(c) => c,
        };
        let predicate = call.relation.clone();
        let op = if tail && i + 1 == goals.len() {
            I::TailCallArgs {
                predicate,
                args: call.args.clone(),
            }
        } else if call.args.is_empty() {
            I::Call { predicate }
        } else {
            I::CallArgs {
                predicate,
                args: call.args.clone(),
            }
        };
        [].iter().cloned().chain(Some(op))
    })
}

fn instructions<'a>(
    module: &'a Module,
    plan: &'a [Layout],
) -> impl Iterator<Item = I> + Clone + 'a {
    let clauses = module.clauses.iter().zip(plan);
    let preamble = clauses.clone().flat_map(|(c, p)| {
        let address = p.address;
        once(I::AssertClause {
            predicate: c.head.relation.clone(),
            address,
        })
        .chain(c.source.as_ref().map(|(head, body)| I::ClauseInfo {
            address,
            head: head.clone(),
            body: body.clone(),
        }))
    });
    let body = clauses.flat_map(|(c, p)| {
        once(I::ClauseHead {
            nvars: c.locals,
            patterns: c.head.args.clone(),
        })
        .chain(goals(&c.goals, p.tail))
        .chain((!p.tail).then_some(I::Proceed))
    });
    preamble
        .chain(goals(&module.entry, false))
        .chain(once(I::Halt))
        .chain(body)
}

struct PlannedModule {
    module: Module,
    clauses: Vec<Layout>,
    length: usize,
}

impl InstructionSource for PlannedModule {
    fn instruction_count(&self) -> usize {
        self.length
    }

    fn instructions(&self) -> impl Iterator<Item = impl std::borrow::Borrow<I>> {
        instructions(&self.module, &self.clauses)
    }

    fn into_instructions(self) -> Vec<I> {
        self.materialize()
    }
}

impl PlannedModule {
    fn new(module: Module) -> Self {
        let (clauses, length) = layout(&module);
        Self {
            module,
            clauses,
            length,
        }
    }

    fn materialize(&self) -> Vec<I> {
        let mut code = Vec::with_capacity(self.length);
        code.extend(instructions(&self.module, &self.clauses));
        debug_assert_eq!(code.len(), self.length);
        code
    }
}

/// Supply the plan directly to the same loader used by serialized code.
pub fn load<H: Host>(module: Module) -> Program<H> {
    Program::load(PlannedModule::new(module))
}

pub fn assemble(module: Module) -> Image {
    let plan = PlannedModule::new(module);
    let code = plan.materialize();
    let mut catalog = HashMap::<String, Vec<usize>>::new();
    for (c, p) in plan.module.clauses.into_iter().zip(plan.clauses) {
        catalog.entry(c.head.relation).or_default().push(p.address);
    }
    (code, catalog)
}

mod facts;
pub use facts::Facts;

/// Load ordered ground facts and a query without building a Clause per row.
/// The caller supplies immutable, variable-free rows with the named arity.
pub fn load_facts<H: Host>(groups: &[Facts<'_>], entry: &[Goal]) -> Program<H> {
    Program::load(facts::FactSource { groups, entry })
}
