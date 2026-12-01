// src/machine/error_handling.rs
//! Error handling for the LAM machine.
//!
//! This module defines the `MachineError` enum for reporting various errors.

use thiserror::Error;
use crate::term::Term;

#[derive(Debug, Error)]
pub enum MachineError {
    /// A processor termination request, deliberately not a catchable Prolog exception.
    #[error("Prolog requested termination with status {0}")]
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
    #[error("Arithmetic error: {0}")]
    ArithmeticError(String),
    #[error("Comparison failed: {0}")]
    ComparisonFailed(String),
    #[error("Uncaught Prolog exception: {0:?}")]
    Exception(Term),
    #[error("Invalid control state: {0}")]
    InvalidControlState(String),
}

impl MachineError {
    pub fn prolog(formal: Term) -> Self {
        Self::Exception(Term::compound("error", vec![formal, Term::str("lam")]))
    }
    pub fn instantiation() -> Self { Self::prolog(Term::str("instantiation_error")) }
    pub fn type_error(expected: &str, actual: Term) -> Self {
        Self::prolog(Term::compound("type_error", vec![Term::str(expected), actual]))
    }
    pub fn evaluable(name: &str, arity: usize) -> Self {
        Self::type_error("evaluable", Term::compound("/",vec![Term::str(name),Term::Const(arity as i64)]))
    }
    /// Convert the legacy arithmetic API's fixed diagnostics at execution
    /// boundaries. Low-level integer callers retain their existing errors.
    pub fn into_prolog(self) -> Self {
        let formal = match &self {
            Self::ArithmeticError(message) => {
                let kind = match message.as_str() {
                    "Division by zero" => "zero_divisor",
                    "Integer overflow (signed 61-bit range)" => "int_overflow",
                    "float_overflow" => "float_overflow",
                    "underflow" => "underflow",
                    "undefined" => "undefined",
                    _ => return self,
                };
                Term::compound("evaluation_error",vec![Term::str(kind)])
            },
            Self::PredicateNotFound(name) => {
                let Some((name,arity)) = name.rsplit_once('/') else { return self; };
                let Ok(arity) = arity.parse::<i64>() else { return self; };
                Term::compound("existence_error",vec![Term::str("procedure"),Term::compound("/",vec![Term::str(name),Term::Const(arity)])])
            },
            _ => return self,
        };
        Self::prolog(formal)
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
