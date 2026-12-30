//! A clause is an ordered alternative with local variable offsets. An opaque
//! instruction sequence may contain local branches and must stay intact.
pub use lam_core::{instruction::Instruction, term::Term};
use std::rc::Rc;

#[derive(Clone, Debug)]
pub struct Call {
    pub relation: String,
    pub args: Rc<[Term]>,
}

#[derive(Debug)]
pub enum Goal {
    Invoke(Call),
    Block(Vec<Instruction>),
}

#[derive(Debug)]
pub struct Clause {
    pub head: Call,
    pub locals: usize,
    pub goals: Vec<Goal>,
    /// A frontend may require a fresh invocation boundary even on tail entry.
    pub needs_frame: bool,
    /// Optional reflection data for hosts that expose source clauses.
    pub source: Option<(Term, Term)>,
}

#[derive(Default)]
pub struct Module {
    pub clauses: Vec<Clause>,
    pub entry: Vec<Goal>,
}
