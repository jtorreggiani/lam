//! Convenience predicates over the same stream cursors used by ISO I/O.
use super::{domain_error, instantiation, Machine, Result, StreamsExt, Term};
use crate::library::{list, LibraryExt};

pub(crate) fn supported(name: &str, arity: usize) -> bool {
    match name {
        "format" => matches!(arity, 2 | 3),
        #[cfg(feature = "readline")]
        "terminal_readline" => arity == 2,
        #[cfg(feature = "readline")]
        "terminal_select" => arity == 3,
        "home_directory" => arity == 1,
        #[cfg(feature = "readline")]
        "terminal_input_pending"
        | "terminal_clear"
        | "terminal_begin_turn"
        | "terminal_end_turn"
        | "terminal_interrupted" => arity == 0,
        "read_line_to_codes" | "read_line_to_string" => arity == 2,
        "read_file_to_codes" => arity == 3,
        _ => false,
    }
}

pub(crate) fn execute(m: &mut Machine, name: &str, args: &[Term]) -> Result<()> {
    match name {
        "format" => crate::format::execute(m, args),
        #[cfg(feature = "readline")]
        "terminal_readline" => terminal_readline(m, args),
        #[cfg(feature = "readline")]
        "terminal_select" => terminal_select(m, args),
        "home_directory" => {
            let path = std::env::home_dir()
                .and_then(|p| p.into_os_string().into_string().ok())
                .ok_or_else(|| super::MachineError::UnificationFailed(String::new()))?;
            m.unify(&args[0], &Term::str(path))
        }
        #[cfg(feature = "readline")]
        "terminal_begin_turn" => {
            #[cfg(unix)]
            if interactive_terminal() {
                let mut streams = m.host.streams.borrow_mut();
                if streams.turn.is_some() {
                    return Err(super::system_error(std::io::Error::other(
                        "terminal turn already active",
                    )));
                }
                streams.turn = Some(super::interrupt::Turn::begin().map_err(super::system_error)?);
            }
            Ok(())
        }
        #[cfg(feature = "readline")]
        "terminal_end_turn" => {
            #[cfg(unix)]
            {
                m.host.streams.borrow_mut().turn = None;
            }
            Ok(())
        }
        #[cfg(feature = "readline")]
        "terminal_interrupted" => {
            if super::interrupted(m) {
                Ok(())
            } else {
                Err(super::MachineError::UnificationFailed(String::new()))
            }
        }
        #[cfg(feature = "readline")]
        "terminal_clear" => {
            if !interactive_terminal() {
                return Err(
                    crate::machine::error_handling::MachineError::UnificationFailed(String::new()),
                );
            }
            // Erase the display and saved lines, then home the cursor.
            m.write_stream_text(&Term::str("user_output"), "\x1b[2J\x1b[3J\x1b[H")?;
            m.flush_prolog_streams()
        }
        #[cfg(feature = "readline")]
        "terminal_input_pending" => {
            // Never consume typeahead or treat piped scripts as interrupts.
            #[cfg(unix)]
            {
                use std::io::{self, IsTerminal};
                if io::stdin().is_terminal()
                    && rustix::io::ioctl_fionread(io::stdin()).unwrap_or(0) > 0
                {
                    return Ok(());
                }
            }
            Err(crate::machine::error_handling::MachineError::UnificationFailed(String::new()))
        }
        "read_file_to_codes" => file_codes(m, args),
        _ => {
            let stream = m.stream_argument(&args[0]);
            let value = match line(m, &stream)? {
                None => Term::str("end_of_file"),
                Some(text) if name == "read_line_to_string" => Term::str(text),
                Some(text) => text_list(m, &text, Term::str("[]"), false)?,
            };
            m.unify(&args[1], &value)
        }
    }
}

#[cfg(feature = "readline")]
fn interactive_terminal() -> bool {
    use std::io::{self, IsTerminal};
    io::stdin().is_terminal()
        && io::stdout().is_terminal()
        && std::env::var("TERM").as_deref() != Ok("dumb")
}

// Return the selected atom, or [] on cancellation. Fail without reading
// anything when the caller is using pipes or a non-interactive terminal.
#[cfg(feature = "readline")]
fn terminal_select(m: &mut Machine, args: &[Term]) -> Result<()> {
    #[cfg(unix)]
    if interactive_terminal() {
        use dialoguer::{console::Term as Terminal, FuzzySelect};
        let label = |t: &Term| match m.uf.resolve_ref(t) {
            Term::Str(s) if !s.chars().any(crate::text::hidden_control) => Ok(s.to_string()),
            Term::Str(_) => Err(domain_error("terminal_label", t)),
            Term::Var(_) => Err(instantiation()),
            _ => Err(super::type_error("atom", t)),
        };
        let title = label(&args[0])?;
        let items = m
            .prolog_list(&args[1])?
            .iter()
            .map(label)
            .collect::<Result<Vec<_>>>()?;
        if items.is_empty() {
            return Err(domain_error("non_empty_list", &args[1]));
        }
        let term = Terminal::stdout();
        let choice = FuzzySelect::new()
            .with_prompt(title)
            .items(&items)
            .default(0)
            .report(false)
            .interact_on_opt(&term);
        let result = match choice {
            Ok(Some(index)) => Term::str(items[index].clone()),
            Ok(None) => Term::str("[]"),
            Err(e) => {
                let _ = term.show_cursor();
                let err = std::io::Error::from(e);
                if err.kind() != std::io::ErrorKind::Interrupted {
                    return Err(super::system_error(err));
                }
                Term::str("[]")
            }
        };
        return m.unify(&args[2], &result);
    }
    Err(super::MachineError::UnificationFailed(String::new()))
}

// Keep line editing opt-in. Ordinary stream reads must retain their existing
// cursor and EOF semantics, including when stdin is a script or a pipe.
#[cfg(feature = "readline")]
fn terminal_readline(m: &mut Machine, args: &[Term]) -> Result<()> {
    let prompt = match m.uf.resolve_ref(&args[0]) {
        Term::Str(s) => s.to_string(),
        Term::Var(_) => return Err(instantiation()),
        value => return Err(super::type_error("atom", value)),
    };
    let input = Term::str("user_input");
    #[cfg(unix)]
    {
        use rustyline::{error::ReadlineError, DefaultEditor};
        use std::io;

        let ready = {
            let io = m.host.streams.borrow();
            let stream = &io.streams[&io.resolve(&input)?];
            stream.pending.is_empty() && !stream.eof
        };
        if ready && interactive_terminal() {
            // Rustyline enables bracketed paste while editing and restores
            // the terminal on return. Keep no editor history between prompts.
            let interrupt = m
                .host
                .streams
                .borrow()
                .turn
                .as_ref()
                .map(|t| t.interrupt.clone());
            let read = || {
                let mut editor = if interrupt.is_some() {
                    let config = rustyline::Config::builder()
                        .keyseq_timeout(Some(40))
                        .build();
                    let mut editor = DefaultEditor::with_config(config)?;
                    editor.bind_sequence(
                        rustyline::KeyEvent::from('\x1b'),
                        rustyline::Cmd::Interrupt,
                    );
                    editor
                } else {
                    DefaultEditor::new()?
                };
                editor.readline(&prompt)
            };
            let result = match read() {
                Ok(text) => Term::compound("line", vec![Term::str(text)]),
                Err(ReadlineError::Interrupted) => {
                    if let Some(signal) = interrupt {
                        signal.cancel();
                    }
                    Term::str("interrupted")
                }
                Err(ReadlineError::Eof) => Term::str("end_of_file"),
                Err(e) => return Err(super::system_error(io::Error::other(e.to_string()))),
            };
            return m.unify(&args[1], &result);
        }
    }
    m.write_stream_text(&Term::str("user_output"), &prompt)?;
    let result = match line(m, &input)? {
        Some(text) => Term::compound("line", vec![Term::str(text)]),
        None => Term::str("end_of_file"),
    };
    m.unify(&args[1], &result)
}

pub(crate) fn column(m: &Machine, stream: &Term) -> Result<usize> {
    let io = m.host.streams.borrow();
    Ok(io.streams[&io.resolve(stream)?].column)
}

fn line(m: &Machine, stream: &Term) -> Result<Option<String>> {
    let mut io = m.host.streams.borrow_mut();
    let id = io.resolve(stream)?;
    let input = io.streams.get_mut(&id).unwrap();
    let mut text = String::new();
    loop {
        // Leave EOF for the next call when returning an unterminated last line.
        if !text.is_empty() {
            input.fill(1)?;
            if input.pending.is_empty() {
                return Ok(Some(text));
            }
        }
        match input
            .read_unit(input.binary, false, stream)?
            .and_then(char::from_u32)
        {
            None => return Ok(None),
            Some('\n') => {
                if text.ends_with('\r') {
                    text.pop();
                }
                return Ok(Some(text));
            }
            Some(c) => text.push(c),
        }
    }
}

pub(crate) fn text_list(m: &mut Machine, text: &str, tail: Term, chars: bool) -> Result<Term> {
    make_list(
        m,
        text.chars().map(|c| {
            if chars {
                Term::str(c.to_string())
            } else {
                Term::Const(c as i64)
            }
        }),
        tail,
    )
}

// Bound the depth of each Rc spine, including when a failed unification
// drops a large file. The intervening logical variables are already bound.
pub(crate) fn make_list(
    m: &mut Machine,
    values: impl DoubleEndedIterator<Item = Term>,
    mut tail: Term,
) -> Result<Term> {
    for (i, value) in values.rev().enumerate() {
        if i != 0 && i % 256 == 0 {
            let id = m.next_var;
            m.next_var += 1;
            m.uf.bind_owned(id, tail)?;
            tail = Term::Var(id);
        }
        tail = Term::compound(".", vec![value, tail]);
    }
    Ok(tail)
}

fn file_codes(m: &mut Machine, args: &[Term]) -> Result<()> {
    let mut options = Vec::new();
    let mut tail = Term::str("[]");
    for option in m.prolog_list(&args[2])? {
        let opt = m.uf.resolve(&option);
        match &opt {
            Term::Compound(f, a) if f.as_ref() == "tail" && a.len() == 1 => tail = a[0].clone(),
            Term::Compound(f, a) if f.as_ref() == "encoding" && a.len() == 1 => {
                let kind = match m.uf.resolve_ref(&a[0]) {
                    Term::Var(_) => return Err(instantiation()),
                    Term::Str(s) if s.as_ref() == "utf8" => "text",
                    Term::Str(s) if s.as_ref() == "octet" => "binary",
                    _ => return Err(domain_error("stream_option", &opt)),
                };
                options.push(Term::compound("type", vec![Term::str(kind)]));
            }
            _ => options.push(opt),
        }
    }
    let handle = Term::Var(m.next_var);
    m.next_var += 1;
    m.open_stream(&[
        args[0].clone(),
        Term::str("read"),
        handle.clone(),
        list(options),
    ])?;
    let stream = m.uf.resolve(&handle);
    let read = (|| -> Result<Vec<u32>> {
        let mut io = m.host.streams.borrow_mut();
        let id = io.resolve(&stream)?;
        let input = io.streams.get_mut(&id).unwrap();
        let mut data = Vec::new();
        while let Some(n) = input.read_unit(input.binary, false, &stream)? {
            data.push(n);
        }
        Ok(data)
    })();
    let close = m.stream_library("close", &[stream]);
    let data = read?;
    close?;
    let value = make_list(m, data.into_iter().map(|n| Term::Const(n.into())), tail)?;
    m.unify(&args[1], &value)
}
