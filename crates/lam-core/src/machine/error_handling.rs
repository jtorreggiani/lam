// src/machine/error_handling.rs
//! Error handling for the LAM machine.
//!
//! This module defines the `MachineError` enum for reporting various errors.

use crate::term::Term;
use thiserror::Error;

#[derive(Debug, Error)]
pub enum MachineError {
    /// A processor termination request, deliberately not a catchable exception.
    #[error("Program requested termination with status {0}")]
    Halt(i64),
    #[error("Register {0} is out of bounds.")]
    RegisterOutOfBounds(usize),
    #[error("Register {0} is uninitialized.")]
    UninitializedRegister(usize),
    #[error("Unification failed: {0}")]
    UnificationFailed(String),
    #[error("Environment missing.")]
    EnvironmentMissing,
    #[error("Predicate not found: {0}")]
    PredicateNotFound(String),
    #[error("Predicate clause not found: {0}")]
    PredicateClauseNotFound(String),
    #[error("No choice point available.")]
    NoChoicePoint,
    #[error("Structure mismatch: expected {expected_functor}/{expected_arity} but found {found_functor}/{found_arity}.")]
    StructureMismatch {
        expected_functor: String,
        expected_arity: usize,
        found_functor: String,
        found_arity: usize,
    },
    #[error("Term in register {0} is not a compound term.")]
    NotACompoundTerm(usize),
    #[error("No indexed clause for predicate {0} with key {1:?}.")]
    NoIndexedClause(String, Term),
    #[error("No index entry for predicate {0} with key {1:?}.")]
    NoIndexEntry(String, Term),
    #[error("Predicate {0} is not in the index.")]
    PredicateNotInIndex(String),
    #[error("No more instructions.")]
    NoMoreInstructions,
    #[error("Expected a bound value")]
    UnboundOperand,
    #[error("Expected {expected}, got {actual:?}")]
    OperandType { expected: String, actual: Term },
    #[error("Unknown arithmetic operation {name}/{arity}")]
    UnknownOperation { name: String, arity: usize },
    #[error("Arithmetic error: {0}")]
    ArithmeticError(String),
    #[error("Comparison failed: {0}")]
    ComparisonFailed(String),
    #[error("Uncaught exception: {0:?}")]
    Exception(Term),
    #[error("Invalid control state: {0}")]
    InvalidControlState(String),
}

impl MachineError {
    pub fn instantiation() -> Self {
        Self::UnboundOperand
    }
    pub fn type_error(expected: &str, actual: Term) -> Self {
        Self::OperandType {
            expected: expected.to_owned(),
            actual,
        }
    }
    pub fn evaluable(name: &str, arity: usize) -> Self {
        Self::UnknownOperation {
            name: name.to_owned(),
            arity,
        }
    }
    /// Returns true if this error represents a *logical failure* (a goal that
    /// did not succeed) rather than a programming/machine error. Logical
    /// failures trigger backtracking when a choice point is available.
    pub fn is_failure(&self) -> bool {
        matches!(
            self,
            MachineError::UnificationFailed(_)
                | MachineError::StructureMismatch { .. }
                | MachineError::NotACompoundTerm(_)
                | MachineError::NoIndexedClause(_, _)
                | MachineError::NoIndexEntry(_, _)
                | MachineError::PredicateClauseNotFound(_)
                | MachineError::ComparisonFailed(_)
        )
    }
}
