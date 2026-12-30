//! One loader for source-compiled and serialized LAM instructions.
use super::{
    core::Vm, error_handling::MachineError, heap::Tagged, host::Host, instruction::Instruction,
};

/// An executable LAM program. Lowering happens before any side effects.
/// A running program is never restarted in a different representation.
pub struct Program<H: Host = ()> {
    layout: Layout<H>,
    cursor: Cursor,
}

enum Cursor {
    Fresh,
    Yielded,
    Done,
}

enum Layout<H: Host> {
    Tagged(Tagged<H>),
    General(Vm<H>),
}

/// A complete, replayable instruction sequence. Both views must agree on
/// instruction order, addresses and length. Reading it must have no effects.
pub trait InstructionSource {
    fn instruction_count(&self) -> usize;
    fn instructions(&self) -> impl Iterator<Item = impl std::borrow::Borrow<Instruction>>;
    fn into_instructions(self) -> Vec<Instruction>;
}

impl InstructionSource for Vec<Instruction> {
    fn instruction_count(&self) -> usize {
        self.len()
    }
    fn instructions(&self) -> impl Iterator<Item = impl std::borrow::Borrow<Instruction>> {
        self.iter()
    }
    fn into_instructions(self) -> Vec<Instruction> {
        self
    }
}

impl<H: Host> Program<H> {
    pub fn load(code: impl InstructionSource) -> Self {
        let lowered = if H::ALLOW_LOWERING {
            Tagged::lower_stream(code.instructions(), code.instruction_count())
        } else {
            None
        };
        let layout = match lowered {
            Some(lowered) => Layout::Tagged(lowered),
            None => Layout::General(Vm::new(10, code.into_instructions())),
        };
        Self {
            layout,
            cursor: Cursor::Fresh,
        }
    }

    /// Diagnostic for optimization tests. This cannot force a representation.
    pub fn is_lowered(&self) -> bool {
        matches!(&self.layout, Layout::Tagged(_))
    }

    /// Abandon remaining answers and report errors from host finalizers.
    pub fn finish(&mut self) -> Result<(), MachineError> {
        self.cursor = Cursor::Done;
        if let Layout::General(vm) = &mut self.layout {
            if !vm.choice_stack.is_empty() {
                H::discard(vm, 0, false)?;
                vm.choice_stack.clear();
            }
        }
        Ok(())
    }

    pub fn run(&mut self) -> Result<(), MachineError> {
        let result = self.advance(false);
        self.cursor = if result.is_ok() {
            Cursor::Yielded
        } else {
            Cursor::Done
        };
        result
    }
}

impl<H: Host> Drop for Program<H> {
    fn drop(&mut self) {
        // Callers needing finalization errors use finish explicitly.
        let _ = self.finish();
    }
}

/// A suspended query owns its bindings and choice points. A successful
/// entry block projects flat ground outputs into registers 0..width.
pub struct Answers<H: Host> {
    program: Program<H>,
    width: usize,
}

impl<H: Host> Program<H> {
    /// Iterate the remaining answers. A solution already returned by run()
    /// is consumed. A failed run leaves no more answers.
    pub fn answers(mut self, width: usize) -> Answers<H> {
        if let Layout::Tagged(state) = &mut self.layout {
            state.project(width);
        }
        Answers {
            program: self,
            width,
        }
    }

    #[inline]
    fn advance(&mut self, retry: bool) -> Result<(), MachineError> {
        match &mut self.layout {
            Layout::Tagged(state) => {
                if retry {
                    state.resume()?;
                }
                state.run()
            }
            Layout::General(state) => {
                if retry {
                    state.resume_search()?;
                }
                state.run()
            }
        }
    }

    fn row(&self, width: usize) -> Result<Vec<Term>, MachineError> {
        fn project(
            width: usize,
            registers: usize,
            mut column: impl FnMut(usize) -> Result<Term, MachineError>,
        ) -> Result<Vec<Term>, MachineError> {
            let mut row = Vec::with_capacity(width.min(registers));
            for index in 0..width {
                row.push(column(index)?);
            }
            Ok(row)
        }
        match &self.layout {
            Layout::Tagged(state) => {
                project(width, state.registers.len(), |index| state.column(index))
            }
            Layout::General(state) => project(width, state.registers.len(), |index| {
                let value = state
                    .registers
                    .get(index)
                    .and_then(Option::as_ref)
                    .ok_or(MachineError::UninitializedRegister(index))?;
                match state.uf.resolve_ref(value) {
                    t @ (Term::Str(_) | Term::Const(_) | Term::Float(_)) => Ok(t.clone()),
                    _ => Err(MachineError::InvalidControlState(
                        "expected a ground scalar column".into(),
                    )),
                }
            }),
        }
    }
}

use super::term::Term;
impl<H: Host> Iterator for Answers<H> {
    type Item = Result<Vec<Term>, MachineError>;
    fn next(&mut self) -> Option<Self::Item> {
        let retry = match self.program.cursor {
            Cursor::Done => return None,
            Cursor::Yielded => true,
            Cursor::Fresh => false,
        };
        self.program.cursor = Cursor::Done;
        let result = self.program.advance(retry);
        match result {
            Err(e) if e.is_failure() || matches!(e, MachineError::NoChoicePoint) => None,
            Err(error) => Some(Err(error)),
            Ok(()) => {
                let row = self.program.row(self.width);
                if row.is_ok() {
                    self.program.cursor = Cursor::Yielded;
                }
                Some(row)
            }
        }
    }
}
impl<H: Host> std::iter::FusedIterator for Answers<H> {}
