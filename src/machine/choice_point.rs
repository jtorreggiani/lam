// src/machine/choice_point.rs
//! Choice point structure for backtracking in the LAM.
//!
//! A choice point no longer snapshots machine state. Instead it records
//! positions in the machine's change trail and the union–find trail; on
//! backtracking, the machine unwinds both trails to those positions, which
//! restores registers, the control stack, the environment stack, and the
//! variable-base bookkeeping in O(changes since the choice point).

use std::rc::Rc;

/// A backtracking point: remaining clause alternatives plus the trail
/// positions needed to rewind the machine to the state at its creation.
#[derive(Debug, Clone)]
pub struct ChoicePoint {
    /// Clause addresses for the predicate, in source order. Shared with the
    /// predicate table (no allocation per call).
    pub alternatives: Rc<Vec<usize>>,
    /// Index into `alternatives` of the next clause to try.
    pub next_alternative: usize,
    /// Machine change-trail length at creation.
    pub trail_len: usize,
    /// Union–find trail length at creation.
    pub uf_trail_len: usize,
    /// The call level (control-stack depth) when this choice point was
    /// created; used by Cut to prune choice points of the current call.
    pub call_level: usize,
}
