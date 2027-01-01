//! A scoped terminal interrupt. Only the VM thread reads stdin, including
//! while waiting on network workers. Pipes never enter this mode.
use rustix::termios::{
    tcgetattr, tcsetattr, LocalModes, OptionalActions, SpecialCodeIndex, Termios,
};
use std::io;
use std::sync::{
    atomic::{AtomicU8, Ordering},
    Arc,
};

const CANCELLED: u8 = 1;
const CLOSED: u8 = 2;

#[derive(Debug, Clone, Default)]
pub(crate) struct Interrupt(Arc<AtomicU8>);

impl Interrupt {
    pub(crate) fn cancel(&self) {
        self.0.store(CANCELLED, Ordering::Relaxed);
    }

    pub(crate) fn poll(&self, streaming: bool) -> bool {
        match self.0.load(Ordering::Relaxed) {
            CANCELLED => return true,
            CLOSED => return false,
            _ => {}
        }
        // VMIN and VTIME are both zero. A read never waits for a newline.
        // Do not let typeahead during execution answer a later approval.
        let mut keys = [0; 256];
        if let Ok(n) = rustix::io::read(io::stdin(), &mut keys) {
            // A complete cursor/function key sequence is not a standalone
            // Esc. Keep Enter as a shortcut only during streaming requests.
            if keys[..n].iter().enumerate().any(|(i, key)| match key {
                27 => !matches!(keys[..n].get(i + 1), Some(b'[' | b'O')),
                3 => true,
                b'\n' | b'\r' => streaming,
                _ => false,
            }) {
                self.cancel();
                return true;
            }
        }
        false
    }
}

pub(crate) struct Turn {
    original: Termios,
    pub(crate) interrupt: Interrupt,
}

impl std::fmt::Debug for Turn {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str("Turn")
    }
}

impl Turn {
    pub(crate) fn begin() -> io::Result<Self> {
        let original = tcgetattr(io::stdin())?;
        let mut mode = original.clone();
        mode.local_modes
            .remove(LocalModes::ICANON | LocalModes::ECHO | LocalModes::ISIG);
        mode.special_codes[SpecialCodeIndex::VMIN] = 0;
        mode.special_codes[SpecialCodeIndex::VTIME] = 0;
        tcsetattr(io::stdin(), OptionalActions::Now, &mode)?;
        Ok(Self {
            original,
            interrupt: Interrupt::default(),
        })
    }
}

impl Drop for Turn {
    fn drop(&mut self) {
        self.interrupt.0.store(CLOSED, Ordering::Relaxed);
        let _ = tcsetattr(io::stdin(), OptionalActions::Now, &self.original);
    }
}
