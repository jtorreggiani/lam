// src/machine/choice_point.rs
//! Choice point structure for backtracking in the LAM.
//!
//! A choice point saves register handles, control frames, and variable-scope
//! bookkeeping, together with change-trail and union-find-trail positions.
//! Backtracking restores those snapshots and unwinds reversible mutations.

use std::rc::Rc;

use crate::machine::frame::Frame;
use crate::machine::term::Term;

/// A backtracking point: remaining clause alternatives plus the trail
/// positions needed to rewind the machine to the state at its creation.
#[derive(Debug, Clone)]
pub struct ChoicePoint<R = ()> {
    /// Clause addresses for the predicate, in source order. Shared with the
    /// predicate table (no allocation per call).
    pub alternatives: Rc<Vec<usize>>,
    /// Index into `alternatives` of the next clause to try.
    pub next_alternative: usize,
    /// Resume address and language-owned state for a nondeterministic host call.
    pub host_retry: Option<(usize, Rc<R>)>,
    /// Shallow snapshot of the register file (terms are Rc-shared, so this
    /// is an O(registers) copy of refcounted handles, not of term trees).
    /// Restoring registers from here is cheaper than trailing every write.
    pub saved_registers: Vec<Option<Term>>,
    /// Snapshot of the control stack (return addresses and cut boundaries);
    /// restoring from here beats trailing every push/pop under the choice
    /// point.
    pub saved_control_stack: Vec<Frame>,
    /// Snapshot of the clause-activation variable bases.
    pub saved_var_base_stack: Vec<usize>,
    /// Variable base at creation.
    pub saved_var_base: usize,
    /// Fresh-variable counter at creation.
    pub saved_next_var: usize,
    /// Machine change-trail length at creation.
    pub trail_len: usize,
    /// Union–find trail length at creation.
    pub uf_trail_len: usize,
    /// The call level (control-stack depth) when this choice point was
    /// created; retained for diagnostics. Cut uses the frame invocation boundary.
    pub call_level: usize,
}
