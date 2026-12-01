// src/machine/frame.rs
//! Control frame holding a return address and predicate cut boundary.

#[derive(Debug, Clone)]
pub struct Frame {
    /// The program counter to return to.
    pub return_pc: usize,
    /// Number of choice points that predate this predicate invocation.
    pub cut_boundary: usize,
}
