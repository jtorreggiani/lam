pub mod ast;
pub mod compiler;
pub mod parser;
pub mod runtime;

pub(crate) mod config;
pub(crate) mod database;
pub(crate) mod library;
pub(crate) mod operators;
pub(crate) mod solutions;
pub(crate) mod text;
use lam_core::{machine, strings};
pub type Machine = machine::core::Vm<Prolog>;
mod host;
mod format;
mod cleanup;
#[cfg(unix)]
mod workspace;
#[cfg(all(unix, feature = "shell"))]
mod shell;
#[cfg(feature = "json")]
mod json;
#[cfg(feature = "network")]
mod network;
pub use host::Prolog;

pub(crate) mod streams;

pub(crate) mod term_io;

pub(crate) mod loader;

pub use term_io::FormatExt;
