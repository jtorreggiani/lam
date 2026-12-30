//! Language services used by LAM instructions. A host owns language state;
//! the VM owns registers, bindings, continuations and rollback.
use super::{core::Vm, error_handling::MachineError, term::Term};
use std::rc::Rc;

type Result<T> = std::result::Result<T, MachineError>;

pub trait Host: Default + Sized {
    /// Opt in only when lowered builtin calls and buffered output preserve
    /// the host's semantics. Custom hosts default to ordinary dispatch.
    const ALLOW_LOWERING: bool = false;
    type Retry: std::fmt::Debug + Clone;
    fn render(&self, term: &Term) -> Result<String> {
        Ok(term.to_string())
    }
    fn output_error(formal: Term) -> MachineError {
        MachineError::Exception(formal)
    }
    fn trace(&self) -> bool {
        false
    }
    fn normalize(&self, error: MachineError) -> MachineError {
        error
    }
    fn clause(&mut self, _address: usize, _head: Term, _body: Term) {}
    fn meta_call(_vm: &mut Vm<Self>, _args: &[Term]) -> Result<()> {
        Err(MachineError::InvalidControlState(
            "no meta-call handler".into(),
        ))
    }
    fn recover(_vm: &mut Vm<Self>, ball: Term) -> Result<()> {
        Err(MachineError::Exception(ball))
    }
    /// The invocation just returned. Its alternatives, if any, are still live.
    fn returned(_vm: &mut Vm<Self>) -> Result<()> { Ok(()) }
    /// Notify the host before abandoning a suffix of the search stack.
    /// An exceptional exit takes precedence over errors raised during unwinding.
    fn discard(_vm: &mut Vm<Self>, _depth: usize, _unwind: bool) -> Result<()> { Ok(()) }
    fn retry(
        _vm: &mut Vm<Self>,
        _query: Rc<Self::Retry>,
        _clauses: Rc<Vec<usize>>,
        _start: usize,
    ) -> Result<()> {
        Err(MachineError::InvalidControlState(
            "no clause handler".into(),
        ))
    }
    fn write(_vm: &mut Vm<Self>, term: Term) -> Result<()> {
        print!("{term}");
        Ok(())
    }
    fn newline(_vm: &mut Vm<Self>) -> Result<()> {
        println!();
        Ok(())
    }
}

/// Bare LAM. No frontend, source database or language configuration required.
impl Host for () {
    const ALLOW_LOWERING: bool = true;
    type Retry = ();
}
