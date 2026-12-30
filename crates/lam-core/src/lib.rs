//! Language-independent logic abstract machine.
pub mod machine;
pub mod strings;
pub use machine::{arithmetic, core, error_handling, instruction, term};
pub type Machine = core::Vm<()>;
