//! Opt-in Unix command execution for trusted Prolog programs. Approval
//! belongs to the calling application. This is not a filesystem sandbox.
use crate::{
    library::{domain_error, error, type_error},
    machine::{error_handling::MachineError, term::Term},
    Machine,
};
use rustix::{
    fs::{fcntl_setfl, OFlags},
    process::{kill_process_group, Pid, Signal},
};
use std::{
    collections::VecDeque,
    io::{self, Read},
    os::unix::process::{CommandExt, ExitStatusExt},
    process::{Command, Stdio},
    thread,
    time::{Duration, Instant},
};

const MAX_BYTES: usize = 50 * 1024;

fn capture(m: &Machine, command: &str, timeout: Duration) -> io::Result<(Term, String)> {
    let (mut reader, writer) = io::pipe()?;
    fcntl_setfl(&reader, OFlags::NONBLOCK)?;
    let mut bash = Command::new("/bin/bash");
    for (name, _) in std::env::vars_os() {
        if name.as_encoded_bytes().starts_with(b"LAM_HTTP_") {
            bash.env_remove(name);
        }
    }
    if crate::streams::interrupted(m) {
        return Err(io::Error::other("cancelled before execution"));
    }
    let mut child = bash
        .args(["--noprofile", "--norc", "-c", "--", command])
        .env_remove("BASH_ENV")
        .env_remove("ENV")
        .stdin(Stdio::null())
        .stderr(writer.try_clone()?)
        .stdout(writer)
        .process_group(0)
        .spawn()?;
    let deadline = Instant::now() + timeout;
    let mut tail = VecDeque::with_capacity(MAX_BYTES);
    let mut clipped = false;
    let mut buffer = [0; 8192];
    let mut status = None;
    // Don't wait for pipe EOF from an inherited descriptor in a background
    // job. Drain buffered data after exit, subject to the same deadline.
    let result = (|| -> io::Result<Term> {
        loop {
            if crate::streams::interrupted(m) {
                return Ok(Term::str("cancelled"));
            }
            if Instant::now() >= deadline {
                return Ok(Term::str("timeout"));
            }
            let count = match reader.read(&mut buffer) {
                Ok(n) => n,
                Err(e) if e.kind() == io::ErrorKind::WouldBlock => 0,
                Err(e) if e.kind() == io::ErrorKind::Interrupted => continue,
                Err(e) => return Err(e),
            };
            if count != 0 {
                let extra = (tail.len() + count).saturating_sub(MAX_BYTES);
                clipped |= extra != 0;
                tail.drain(..extra);
                tail.extend(&buffer[..count]);
                continue;
            }
            if let Some(exit) = status {
                return Ok(exit);
            }
            if let Some(exit) = child.try_wait()? {
                status = Some(match exit.code() {
                    Some(n) => Term::Const(n as i64),
                    None => Term::compound(
                        "signal",
                        vec![Term::Const(exit.signal().unwrap_or(0) as i64)],
                    ),
                });
            } else {
                thread::sleep(Duration::from_millis(10));
            }
        }
    })();
    // Only signal the group while we still own its unreaped leader.
    if child.try_wait()?.is_none() {
        let _ = kill_process_group(Pid::from_child(&child), Signal::Kill);
        let _ = child.kill();
        child.wait()?;
    }
    let bytes = tail.make_contiguous();
    let mut lines = 0;
    let mut start = 0;
    for (i, &b) in bytes.iter().enumerate().rev() {
        if b == b'\n' && i + 1 != bytes.len() {
            lines += 1;
            if lines == 2000 {
                start = i + 1;
                clipped = true;
                break;
            }
        }
    }
    let mut output = String::new();
    if clipped {
        output.push_str("[Earlier output truncated]\n");
    }
    output.push_str(&String::from_utf8_lossy(&bytes[start..]));
    Ok((result?, output))
}

pub(crate) fn execute(m: &mut Machine, args: &[Term]) -> Result<(), MachineError> {
    let command = match m.uf.resolve_ref(&args[0]) {
        Term::Str(s) => s,
        v => return Err(type_error("atom", v)),
    };
    let seconds = match m.uf.resolve_ref(&args[1]) {
        Term::Const(n @ 1..=300) => *n as u64,
        v => return Err(domain_error("timeout_seconds", v)),
    };
    let (status, output) = capture(m, command, Duration::from_secs(seconds)).map_err(|e| {
        error(Term::compound(
            "shell_error",
            vec![Term::str(e.to_string())],
        ))
    })?;
    m.unify(&args[2], &status)?;
    m.unify(&args[3], &Term::str(output))
}
