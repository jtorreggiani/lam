// src/machine/frame.rs
//! Control frame holding a return address and predicate cut boundary.

use crate::machine::term::Term;
use std::rc::Rc;

#[derive(Debug, Clone)]
pub struct Frame {
    /// The program counter to return to.
    pub return_pc: usize,
    /// Number of choice points that predate this predicate invocation.
    pub cut_boundary: usize,
    /// Active handler for this invocation; choice-point snapshots preserve it.
    pub handler: Option<Rc<ExceptionHandler>>,
}

/// State at entry to catch/3. Sharing snapshots avoids copying them on every
/// choice point in the protected goal. Parent snapshots form an acyclic chain.
#[derive(Debug)]
pub struct ExceptionHandler {
    pub return_pc: usize,
    pub choice_depth: usize,
    pub trail_len: usize,
    pub uf_trail_len: usize,
    pub registers: Vec<Option<Term>>,
    pub frames: Vec<Frame>,
    pub var_base_stack: Vec<usize>,
    pub var_base: usize,
    pub next_var: usize,
    pub catcher: Term,
    pub recovery: Term,
}
