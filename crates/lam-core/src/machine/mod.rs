// src/machine/mod.rs
//! The machine module.
//!
//! This module re-exports all the submodules that make up the LAM machine.

pub mod arithmetic;
pub mod builtins;
pub mod choice_point;
pub mod core;
pub mod dispatch;
pub mod error_handling;
pub mod execution;
pub mod frame;
mod heap;
mod program;
pub use program::{Answers, InstructionSource, Program};
pub mod instruction_parser;
pub mod instruction;
pub mod lambda;
pub mod term;
pub mod unification;
pub mod numeric;
pub mod host;
mod driver;
