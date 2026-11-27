// src/lib.rs
//! LAM (Logic Abstract Machine) library.
//!
//! An abstract machine for logic programming: unification, backtracking,
//! first-argument indexing, last-call optimization, and arithmetic — plus a
//! compiler from a basic Prolog subset onto the machine.
//!
//! - [`machine`] — the abstract machine (see `machine::core` for the
//!   architecture map).
//! - [`prolog`] — parser, AST, and compiler for the Prolog surface syntax.

// Re-export the machine modules for use in the library.
pub mod machine;
pub mod prolog;

// Re-export the specific modules for use in the library.
pub use machine::core;
pub use machine::term;
pub use machine::error_handling;
pub use machine::arithmetic;
pub use machine::instruction;

