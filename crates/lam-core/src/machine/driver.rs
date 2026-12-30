//! Shared execution policy. Static dispatch lets the compiler inline opcode
//! dispatch into the loop, including for lowered instruction sequences.
use super::error_handling::MachineError;

pub(super) trait Dispatch<Code: ?Sized> {
    fn finished(&self, code: &Code) -> bool;
    fn next_instruction(&mut self, code: &Code) -> Result<(), MachineError>;
    fn retry(&mut self) -> Result<(), MachineError>;

    #[inline(always)]
    fn drive(&mut self, code: &Code) -> Result<(), MachineError> {
        while !self.finished(code) {
            match self.next_instruction(code) {
                Ok(()) => {}
                Err(error) if error.is_failure() => match self.retry() {
                    Ok(()) => {}
                    Err(MachineError::NoChoicePoint) => return Err(error),
                    Err(stop) => return Err(stop),
                },
                Err(error) => return Err(error),
            }
        }
        Ok(())
    }
}

use super::{
    core::{State, Storage},
    host::Host,
};

pub(super) trait Prune {
    fn before_prune(&mut self, _depth: usize) -> Result<(), MachineError> { Ok(()) }
    fn after_prune(&mut self);
}

impl<H: Host, S: Storage> State<H, S> {
    #[inline]
    pub(super) fn prune(&mut self, depth: usize) -> Result<(), MachineError>
    where
        Self: Prune,
    {
        self.before_prune(depth)?;
        self.choice_stack.truncate(depth);
        self.after_prune();
        Ok(())
    }

    pub(super) fn prune_mark(&mut self, mark: Option<i64>) -> Result<(), MachineError>
    where
        Self: Prune,
    {
        let depth = mark
            .and_then(|n| usize::try_from(n).ok())
            .filter(|n| *n <= self.choice_stack.len())
            .ok_or_else(|| {
                MachineError::InvalidControlState("Invalid choice-point marker".into())
            })?;
        self.prune(depth)
    }
}
