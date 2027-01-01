//! Stream state is shared by meta-evaluators and is deliberately not trailed:
//! reading, writing, selecting, opening and closing survive backtracking.
pub(crate) mod helpers;
#[cfg(all(unix, feature = "readline"))]
pub(crate) mod interrupt;

pub(crate) fn interrupted(_machine: &Machine) -> bool {
    #[cfg(all(unix, feature = "readline"))]
    if let Some(turn) = &_machine.host.streams.borrow().turn {
        return turn.interrupt.poll(false);
    }
    false
}
#[cfg(feature = "network")]
pub(crate) mod sockets;
use super::library::{domain_error, error, instantiation, type_error};
use crate::library::LibraryExt;
use crate::machine::{error_handling::MachineError, term::Term};
use crate::text::TextExt;
use crate::Machine;
use std::{
    collections::{BTreeMap, VecDeque},
    fs::{File, OpenOptions},
    io::{self, BufReader, Read, Seek, SeekFrom, Write},
};
type Result<T> = std::result::Result<T, MachineError>;

pub(crate) fn supported(name: &str, arity: usize) -> bool {
    match name {
        "open" => arity == 3 || arity == 4,
        "close" => arity == 1 || arity == 2,
        "current_input" | "current_output" | "set_input" | "set_output" => arity == 1,
        "flush_output" | "at_end_of_stream" => arity <= 1,
        "stream_property" | "set_stream_position" => arity == 2,
        "get_char" | "get_code" | "get_byte" | "peek_char" | "peek_code" | "peek_byte"
        | "put_char" | "put_code" | "put_byte" => arity == 1 || arity == 2,
        "nl" => arity == 1,
        _ => false,
    }
}
fn stream_term(id: usize) -> Term {
    Term::compound("$stream", vec![Term::Const(id as i64)])
}
fn permission(action: &str, kind: &str, culprit: &Term) -> MachineError {
    error(Term::compound(
        "permission_error",
        vec![Term::str(action), Term::str(kind), culprit.clone()],
    ))
}
fn existence(culprit: &Term) -> MachineError {
    error(Term::compound(
        "existence_error",
        vec![Term::str("stream"), culprit.clone()],
    ))
}
fn representation(kind: &str) -> MachineError {
    error(Term::compound(
        "representation_error",
        vec![Term::str(kind)],
    ))
}
fn system_error(e: io::Error) -> MachineError {
    // Context retains OS information without making it part of the ISO formal term.
    MachineError::Exception(Term::compound(
        "error",
        vec![Term::str("system_error"), Term::str(e.to_string())],
    ))
}
#[derive(Debug)]
enum Device {
    File(BufReader<File>),
    #[cfg(feature = "network")]
    Tcp(BufReader<std::net::TcpStream>),
    #[cfg(feature = "network")]
    Http(BufReader<lam_net::ResponseBody>),
    Input,
    Output,
    Error,
}
#[derive(Debug, Clone, Copy, PartialEq)]
enum Mode {
    Read,
    Write,
    Append,
}
impl Mode {
    fn name(self) -> &'static str {
        match self {
            Self::Read => "read",
            Self::Write => "write",
            Self::Append => "append",
        }
    }
}
#[derive(Debug, Clone, Copy)]
enum EofAction {
    Error,
    Code,
    Reset,
}
impl EofAction {
    fn name(self) -> &'static str {
        match self {
            Self::Error => "error",
            Self::Code => "eof_code",
            Self::Reset => "reset",
        }
    }
}
#[derive(Debug)]
struct Stream {
    device: Device,
    mode: Mode,
    binary: bool,
    reposition: bool,
    eof_action: EofAction,
    file_name: Option<String>,
    pending: VecDeque<u8>,
    eof: bool,
    past: bool,
    offset: u64,
    column: usize,
}
impl Stream {
    fn new(device: Device, mode: Mode) -> Self {
        Self {
            device,
            mode,
            binary: false,
            reposition: false,
            eof_action: EofAction::Error,
            file_name: None,
            pending: VecDeque::new(),
            eof: false,
            past: false,
            offset: 0,
            column: 0,
        }
    }
    fn check(&self, input: bool, binary: Option<bool>, culprit: &Term) -> Result<()> {
        let action = if input { "input" } else { "output" };
        if (self.mode == Mode::Read) != input {
            return Err(permission(action, "stream", culprit));
        }
        if let Some(binary) = binary {
            if binary != self.binary {
                return Err(permission(
                    action,
                    if self.binary {
                        "binary_stream"
                    } else {
                        "text_stream"
                    },
                    culprit,
                ));
            }
        }
        Ok(())
    }
    fn prepare_read(&mut self, culprit: &Term) -> Result<()> {
        if self.past {
            match self.eof_action {
                EofAction::Error => return Err(permission("input", "past_end_of_stream", culprit)),
                EofAction::Reset => {
                    self.past = false;
                    self.eof = false;
                }
                EofAction::Code => {}
            }
        }
        Ok(())
    }
    fn fill(&mut self, count: usize) -> Result<()> {
        while self.pending.len() < count && !self.eof {
            let mut byte = [0u8];
            let read = match &mut self.device {
                Device::File(file) => file.read(&mut byte),
                #[cfg(feature = "network")]
                Device::Tcp(socket) => socket.read(&mut byte),
                #[cfg(feature = "network")]
                Device::Http(body) => body.read(&mut byte),
                Device::Input => io::stdin().read(&mut byte),
                _ => unreachable!("direction validated"),
            };
            match read {
                Ok(0) => self.eof = true,
                Ok(_) => self.pending.push_back(byte[0]),
                Err(e) if e.kind() == io::ErrorKind::Interrupted => continue,
                Err(e) => return Err(system_error(e)),
            }
        }
        Ok(())
    }
    /// Decode one UTF-8 scalar or one byte. Peeking buffers bytes without
    /// changing the logical position or turning `at` EOF into `past` EOF.
    fn read_unit(&mut self, binary: bool, peek: bool, culprit: &Term) -> Result<Option<u32>> {
        self.check(true, Some(binary), culprit)?;
        self.prepare_read(culprit)?;
        self.fill(1)?;
        let Some(&first) = self.pending.front() else {
            if !peek {
                self.past = true;
            }
            return Ok(None);
        };
        let count = if binary {
            1
        } else {
            match first {
                0..=0x7f => 1,
                0xc2..=0xdf => 2,
                0xe0..=0xef => 3,
                0xf0..=0xf4 => 4,
                _ => return Err(representation("character")),
            }
        };
        self.fill(count)?;
        let bytes: Vec<_> = self.pending.iter().copied().take(count).collect();
        let value = if binary {
            first as u32
        } else {
            std::str::from_utf8(&bytes)
                .ok()
                .and_then(|s| s.chars().next())
                .filter(|_| bytes.len() == count)
                .ok_or_else(|| representation("character"))? as u32
        };
        if !peek {
            self.pending.drain(..count);
            self.offset += count as u64;
        }
        Ok(Some(value))
    }
    fn write(&mut self, bytes: &[u8], binary: bool, culprit: &Term) -> Result<()> {
        self.check(false, Some(binary), culprit)?;
        let result = match &mut self.device {
            Device::File(file) => file.get_mut().write_all(bytes),
            #[cfg(feature = "network")]
            Device::Tcp(socket) => socket.get_mut().write_all(bytes),
            Device::Output => io::stdout().write_all(bytes),
            Device::Error => io::stderr().write_all(bytes),
            _ => unreachable!("direction validated"),
        };
        result.map_err(system_error)?;
        self.offset += bytes.len() as u64;
        if !binary {
            // Text output is always UTF-8. Count scalar positions for format.
            let text = std::str::from_utf8(bytes).expect("text stream writes UTF-8");
            self.column = match text.rsplit_once('\n') {
                Some((_, last)) => last.chars().count(),
                None => self.column + text.chars().count(),
            };
        }
        if self.mode == Mode::Append {
            if let Device::File(file) = &mut self.device {
                if let Ok(offset) = file.stream_position() {
                    self.offset = offset;
                }
            }
        }
        // Interactive standard output must remain visible before subsequent input.
        if !matches!(self.device, Device::File(_)) {
            self.flush()?;
        }
        Ok(())
    }
    fn flush(&mut self) -> Result<()> {
        match &mut self.device {
            Device::File(file) => file.get_mut().flush(),
            #[cfg(feature = "network")]
            Device::Tcp(socket) => socket.get_mut().flush(),
            Device::Output => io::stdout().flush(),
            Device::Error => io::stderr().flush(),
            #[cfg(feature = "network")]
            Device::Http(_) => Ok(()),
            Device::Input => Ok(()),
        }
        .map_err(system_error)
    }
    /// Property enumeration must not block waiting for terminal/pipe input.
    /// Regular files allow an exact EOF query without consuming a byte.
    fn reported_end(&self) -> Result<&'static str> {
        if self.past {
            return Ok("past");
        }
        if !self.pending.is_empty() {
            return Ok("not");
        }
        if self.eof {
            return Ok("at");
        }
        if let Device::File(file) = &self.device {
            let metadata = file.get_ref().metadata().map_err(system_error)?;
            if metadata.is_file() && self.offset >= metadata.len() {
                return Ok("at");
            }
        }
        Ok("not")
    }
    fn end_state(&mut self) -> Result<&'static str> {
        if self.mode != Mode::Read {
            return Ok("not");
        }
        if self.past {
            return Ok("past");
        }
        self.fill(1)?;
        Ok(if self.pending.is_empty() { "at" } else { "not" })
    }
}
#[derive(Debug)]
pub(crate) struct Streams {
    #[cfg(all(unix, feature = "readline"))]
    pub(crate) turn: Option<interrupt::Turn>,
    streams: BTreeMap<usize, Stream>,
    aliases: BTreeMap<String, usize>,
    next_id: usize,
    pub(crate) input: usize,
    pub(crate) output: usize,
    positions: BTreeMap<usize, (usize, u64)>,
    position_ids: BTreeMap<(usize, u64), usize>,
    next_position: usize,
    #[cfg(feature = "network")]
    sockets: BTreeMap<usize, sockets::Socket>,
}
impl Default for Streams {
    fn default() -> Self {
        Self {
            #[cfg(all(unix, feature = "readline"))]
            turn: None,
            streams: [
                (0, Stream::new(Device::Input, Mode::Read)),
                (1, Stream::new(Device::Output, Mode::Write)),
                (2, Stream::new(Device::Error, Mode::Write)),
            ]
            .into(),
            aliases: [
                ("user_input".into(), 0),
                ("user_output".into(), 1),
                ("user_error".into(), 2),
            ]
            .into(),
            next_id: 3,
            input: 0,
            output: 1,
            positions: BTreeMap::new(),
            position_ids: BTreeMap::new(),
            next_position: 0,
            #[cfg(feature = "network")]
            sockets: BTreeMap::new(),
        }
    }
}
impl Streams {
    fn resolve(&self, term: &Term) -> Result<usize> {
        let id = match term {
            Term::Var(_) => return Err(instantiation()),
            Term::Str(name) => *self
                .aliases
                .get(name.as_ref())
                .ok_or_else(|| existence(term))?,
            Term::Compound(f, a) if f.as_ref() == "$stream" && a.len() == 1 => match a[0] {
                Term::Const(n) if n >= 0 => n as usize,
                _ => return Err(domain_error("stream_or_alias", term)),
            },
            _ => return Err(domain_error("stream_or_alias", term)),
        };
        if self.streams.contains_key(&id) {
            Ok(id)
        } else {
            Err(existence(term))
        }
    }
}
pub(crate) trait StreamsExt {
    fn flush_prolog_streams(&self) -> Result<()>;
    fn term_io_stream(&self, explicit: Option<&Term>, input: bool) -> Result<Term>;
    fn read_stream_char(&self, stream: &Term, peek: bool) -> Result<Option<char>>;
    fn term_reader_char(&self, stream: &Term, mode: usize) -> Result<Option<char>>;
    fn write_stream_text(&self, stream: &Term, text: &str) -> Result<()>;
    fn write_current_text(&self, text: &str) -> Result<()>;
    fn stream_argument(&self, term: &Term) -> Term;
    fn stream_options(&self, term: &Term, kind: &str) -> Result<Vec<(String, Term, Term)>>;
    fn stream_library(&mut self, name: &str, args: &[Term]) -> Result<()>;
    fn open_stream(&mut self, args: &[Term]) -> Result<()>;
    fn stream_properties(&mut self, args: &[Term]) -> Result<()>;
}
impl StreamsExt for Machine {
    fn flush_prolog_streams(&self) -> Result<()> {
        for stream in self.host.streams.borrow_mut().streams.values_mut() {
            if stream.mode != Mode::Read {
                stream.flush()?;
            }
        }
        Ok(())
    }

    fn term_io_stream(&self, explicit: Option<&Term>, input: bool) -> Result<Term> {
        let io = self.host.streams.borrow();
        let term = explicit
            .map(|t| self.stream_argument(t))
            .unwrap_or_else(|| stream_term(if input { io.input } else { io.output }));
        let id = io.resolve(&term)?;
        io.streams[&id].check(input, Some(false), &term)?;
        Ok(term)
    }
    fn read_stream_char(&self, stream: &Term, peek: bool) -> Result<Option<char>> {
        let mut io = self.host.streams.borrow_mut();
        let id = io.resolve(stream)?;
        Ok(io
            .streams
            .get_mut(&id)
            .unwrap()
            .read_unit(false, peek, stream)?
            .map(|n| char::from_u32(n).unwrap()))
    }
    fn term_reader_char(&self, stream: &Term, mode: usize) -> Result<Option<char>> {
        if mode < 2 {
            return self.read_stream_char(stream, mode == 1);
        }
        let mut io = self.host.streams.borrow_mut();
        let id = io.resolve(stream)?;
        let s = io.streams.get_mut(&id).unwrap();
        let mut offset = 0;
        for index in 0..2 {
            s.fill(offset + 1)?;
            let Some(&first) = s.pending.get(offset) else {
                return Ok(None);
            };
            let size = match first {
                0..=0x7f => 1,
                0xc2..=0xdf => 2,
                0xe0..=0xef => 3,
                0xf0..=0xf4 => 4,
                _ => return Err(representation("character")),
            };
            s.fill(offset + size)?;
            let bytes: Vec<_> = s.pending.iter().skip(offset).take(size).copied().collect();
            let ch = std::str::from_utf8(&bytes)
                .ok()
                .and_then(|v| v.chars().next())
                .ok_or_else(|| representation("character"))?;
            if index == 1 {
                return Ok(Some(ch));
            }
            offset += size;
        }
        unreachable!()
    }
    fn write_stream_text(&self, stream: &Term, text: &str) -> Result<()> {
        let mut io = self.host.streams.borrow_mut();
        let id = io.resolve(stream)?;
        io.streams
            .get_mut(&id)
            .unwrap()
            .write(text.as_bytes(), false, stream)
    }
    /// Shared by legacy write/nl and explicit stream predicates.
    fn write_current_text(&self, text: &str) -> Result<()> {
        let mut io = self.host.streams.borrow_mut();
        let id = io.output;
        io.streams
            .get_mut(&id)
            .unwrap()
            .write(text.as_bytes(), false, &stream_term(id))
    }
    fn stream_argument(&self, term: &Term) -> Term {
        // Stream handles are immutable terms. Resolve their argument too so a
        // handle unified through a partially instantiated structure is usable.
        let t = self.uf.resolve(term);
        if let Term::Compound(f, a) = &t {
            if f.as_ref() == "$stream" && a.len() == 1 {
                return Term::compound("$stream", vec![self.uf.resolve(&a[0])]);
            }
        }
        t
    }
    fn stream_options(&self, term: &Term, kind: &str) -> Result<Vec<(String, Term, Term)>> {
        self.prolog_list(term)?
            .into_iter()
            .map(|t| {
                let t = self.uf.resolve(&t);
                if matches!(t, Term::Var(_)) {
                    return Err(instantiation());
                }
                let Term::Compound(f, a) = &t else {
                    return Err(domain_error(kind, &t));
                };
                if a.len() != 1 {
                    return Err(domain_error(kind, &t));
                }
                let known = if kind == "close_option" {
                    f.as_ref() == "force"
                } else {
                    matches!(f.as_ref(), "alias" | "type" | "reposition" | "eof_action")
                };
                if !known {
                    return Err(domain_error(kind, &t));
                }
                let value = self.uf.resolve(&a[0]);
                if matches!(value, Term::Var(_)) {
                    return Err(instantiation());
                }
                Ok((f.to_string(), value, t))
            })
            .collect()
    }
    fn stream_library(&mut self, name: &str, args: &[Term]) -> Result<()> {
        match name {
            "open" => return self.open_stream(args),
            "stream_property" => return self.stream_properties(args),
            "current_input" | "current_output" => {
                let t = self.uf.resolve(&args[0]);
                if !matches!(t, Term::Var(_))
                    && !matches!(&t,Term::Compound(f,a) if f.as_ref()=="$stream"&&a.len()==1&&matches!(a[0],Term::Const(n) if n>=0))
                {
                    return Err(domain_error("stream", &t));
                }
                let io = self.host.streams.borrow();
                let id = if name == "current_input" {
                    io.input
                } else {
                    io.output
                };
                drop(io);
                return self.unify(&args[0], &stream_term(id));
            }
            _ => {}
        }
        // Resolve aliases before validating the direction; use the supplied
        // term, rather than an internal ID, as the exception culprit.
        let implicit = match name {
            "flush_output" | "at_end_of_stream" => args.is_empty(),
            "nl" => false,
            "close" | "set_input" | "set_output" | "set_stream_position" => false,
            _ => args.len() == 1,
        };
        let input = name.starts_with("get_")
            || name.starts_with("peek_")
            || name == "at_end_of_stream"
            || name == "set_input";
        let stream = if implicit {
            let io = self.host.streams.borrow();
            stream_term(if input { io.input } else { io.output })
        } else {
            self.stream_argument(&args[0])
        };
        if matches!(stream, Term::Var(_)) {
            return Err(instantiation());
        }
        let id = self.host.streams.borrow().resolve(&stream)?;
        if name == "set_input" || name == "set_output" {
            let mut io = self.host.streams.borrow_mut();
            io.streams[&id].check(input, None, &stream)?;
            if input {
                io.input = id;
            } else {
                io.output = id;
            }
            return Ok(());
        }
        if name == "close" {
            let mut force = false;
            if args.len() == 2 {
                for (key, value, option) in self.stream_options(&args[1], "close_option")? {
                    if key != "force"
                        || !matches!(&value,Term::Str(s) if s.as_ref()=="true"||s.as_ref()=="false")
                    {
                        return Err(domain_error("close_option", &option));
                    }
                    force = matches!(&value,Term::Str(s) if s.as_ref()=="true");
                }
            }
            let mut io = self.host.streams.borrow_mut();
            if id < 3 {
                return Ok(());
            }
            let result = io.streams.get_mut(&id).unwrap().flush();
            if !force {
                result?;
            }
            #[cfg(feature = "network")]
            if let Device::Tcp(socket) = &io.streams[&id].device {
                use std::net::Shutdown;
                let half = if io.streams[&id].mode == Mode::Read {
                    Shutdown::Read
                } else {
                    Shutdown::Write
                };
                let _ = socket.get_ref().shutdown(half);
            }
            io.streams.remove(&id);
            io.aliases.retain(|_, v| *v != id);
            io.positions.retain(|_, (owner, _)| *owner != id);
            io.position_ids.retain(|(owner, _), _| *owner != id);
            if io.input == id {
                io.input = 0;
            }
            if io.output == id {
                io.output = 1;
            }
            return Ok(());
        }
        if name == "set_stream_position" {
            let position = self.uf.resolve(&args[1]);
            if matches!(position, Term::Var(_)) {
                return Err(instantiation());
            }
            let Term::Compound(f, a) = &position else {
                return Err(domain_error("stream_position", &position));
            };
            let token = if f.as_ref() == "$stream_position" && a.len() == 1 {
                match self.uf.resolve(&a[0]) {
                    Term::Const(n) if n >= 0 => n as usize,
                    _ => return Err(domain_error("stream_position", &position)),
                }
            } else {
                return Err(domain_error("stream_position", &position));
            };
            let mut io = self.host.streams.borrow_mut();
            let &(owner, offset) = io
                .positions
                .get(&token)
                .ok_or_else(|| domain_error("stream_position", &position))?;
            if owner != id {
                return Err(domain_error("stream_position", &position));
            }
            let s = io.streams.get_mut(&id).unwrap();
            if !s.reposition {
                return Err(permission("reposition", "stream", &stream));
            }
            let Device::File(file) = &mut s.device else {
                return Err(permission("reposition", "stream", &stream));
            };
            file.seek(SeekFrom::Start(offset)).map_err(system_error)?;
            s.pending.clear();
            s.offset = offset;
            s.column = 0;
            s.eof = false;
            s.past = false;
            return Ok(());
        }
        if name == "at_end_of_stream" {
            let mut io = self.host.streams.borrow_mut();
            let s = io.streams.get_mut(&id).unwrap();
            s.check(true, None, &stream)?;
            return if s.end_state()? == "not" {
                Err(MachineError::UnificationFailed(String::new()))
            } else {
                Ok(())
            };
        }
        if name == "flush_output" {
            let mut io = self.host.streams.borrow_mut();
            let s = io.streams.get_mut(&id).unwrap();
            s.check(false, None, &stream)?;
            return s.flush();
        }
        if name == "nl" {
            return self
                .host
                .streams
                .borrow_mut()
                .streams
                .get_mut(&id)
                .unwrap()
                .write(b"\n", false, &stream);
        }
        let target = args.last().unwrap();
        let value = self.uf.resolve(target);
        let binary = name.ends_with("byte");
        let character = name.ends_with("char");
        if input {
            if !matches!(value, Term::Var(_)) {
                validate_unit(&value, binary, character, true)?;
            }
            let read = self
                .host
                .streams
                .borrow_mut()
                .streams
                .get_mut(&id)
                .unwrap()
                .read_unit(binary, name.starts_with("peek_"), &stream)?;
            let result = if character {
                Term::str(
                    read.map(|n| char::from_u32(n).unwrap().to_string())
                        .unwrap_or("end_of_file".into()),
                )
            } else {
                Term::Const(read.map_or(-1, |n| n as i64))
            };
            self.unify(target, &result)
        } else {
            let unit = validate_unit(&value, binary, character, false)?.unwrap();
            let mut bytes = [0u8; 4];
            let data = if binary {
                bytes[0] = unit as u8;
                &bytes[..1]
            } else {
                char::from_u32(unit)
                    .unwrap()
                    .encode_utf8(&mut bytes)
                    .as_bytes()
            };
            self.host
                .streams
                .borrow_mut()
                .streams
                .get_mut(&id)
                .unwrap()
                .write(data, binary, &stream)
        }
    }
    fn open_stream(&mut self, args: &[Term]) -> Result<()> {
        let path = self.uf.resolve(&args[0]);
        let mode = self.uf.resolve(&args[1]);
        let output = self.uf.resolve(&args[2]);
        if matches!(path, Term::Var(_)) || matches!(mode, Term::Var(_)) {
            return Err(instantiation());
        }
        let Term::Str(path_text) = &path else {
            return Err(domain_error("source_sink", &path));
        };
        let mode = match &mode {
            Term::Str(s) if s.as_ref() == "read" => Mode::Read,
            Term::Str(s) if s.as_ref() == "write" => Mode::Write,
            Term::Str(s) if s.as_ref() == "append" => Mode::Append,
            _ => return Err(domain_error("io_mode", &mode)),
        };
        if !matches!(output, Term::Var(_)) {
            return Err(error(Term::compound("uninstantiation_error", vec![output])));
        }
        let mut alias = None;
        let mut binary = false;
        let mut reposition = false;
        let mut eof_action = EofAction::Error;
        if args.len() == 4 {
            for (key, value, option) in self.stream_options(&args[3], "stream_option")? {
                let Term::Str(v) = &value else {
                    return Err(domain_error("stream_option", &option));
                };
                match (key.as_str(), v.as_ref()) {
                    ("alias", _) => alias = Some(v.to_string()),
                    ("type", "text") => binary = false,
                    ("type", "binary") => binary = true,
                    ("reposition", "true") => reposition = true,
                    ("reposition", "false") => reposition = false,
                    ("eof_action", "error") => eof_action = EofAction::Error,
                    ("eof_action", "eof_code") => eof_action = EofAction::Code,
                    ("eof_action", "reset") => eof_action = EofAction::Reset,
                    _ => return Err(domain_error("stream_option", &option)),
                }
            }
        }
        let mut io = self.host.streams.borrow_mut();
        if let Some(alias) = &alias {
            if io.aliases.contains_key(alias) {
                return Err(permission(
                    "open",
                    "source_sink",
                    &Term::compound("alias", vec![Term::str(alias.as_str())]),
                ));
            }
        }
        let mut options = OpenOptions::new();
        match mode {
            Mode::Read => {
                options.read(true);
            }
            Mode::Write => {
                options.write(true).create(true).truncate(true);
            }
            Mode::Append => {
                options.append(true).create(true);
            }
        }
        let mut file = options
            .open(path_text.as_ref())
            .map_err(|e| match e.kind() {
                io::ErrorKind::NotFound => error(Term::compound(
                    "existence_error",
                    vec![Term::str("source_sink"), path.clone()],
                )),
                io::ErrorKind::PermissionDenied => permission("open", "source_sink", &path),
                _ => system_error(e),
            })?;
        let offset = if mode == Mode::Append {
            file.seek(SeekFrom::End(0)).map_err(system_error)?
        } else {
            0
        };
        if reposition && file.stream_position().is_err() {
            return Err(permission("open", "source_sink", &path));
        }
        let mut s = Stream::new(Device::File(BufReader::new(file)), mode);
        s.binary = binary;
        s.reposition = reposition;
        s.eof_action = eof_action;
        s.file_name = Some(path_text.to_string());
        s.offset = offset;
        let id = io.next_id;
        io.next_id += 1;
        io.streams.insert(id, s);
        if let Some(alias) = alias {
            io.aliases.insert(alias, id);
        }
        drop(io);
        self.unify(&args[2], &stream_term(id))
    }
    fn stream_properties(&mut self, args: &[Term]) -> Result<()> {
        let stream = self.stream_argument(&args[0]);
        let property = self.uf.resolve(&args[1]);
        if !matches!(property, Term::Var(_)) {
            match &property {
                Term::Str(s) if matches!(s.as_ref(), "input" | "output") => {}
                Term::Compound(f, a)
                    if a.len() == 1
                        && matches!(
                            f.as_ref(),
                            "file_name"
                                | "mode"
                                | "alias"
                                | "position"
                                | "end_of_stream"
                                | "eof_action"
                                | "reposition"
                                | "type"
                        ) =>
                {
                    if f.as_ref() != "position" {
                        let value = self.uf.resolve(&a[0]);
                        if !matches!(value, Term::Var(_) | Term::Str(_)) {
                            return Err(type_error("atom", &value));
                        }
                    }
                }
                _ => return Err(domain_error("stream_property", &property)),
            }
        }
        let mut io = self.host.streams.borrow_mut();
        // ISO stream_property takes a stream term, not an alias.
        let ids = if matches!(stream, Term::Var(_)) {
            io.streams.keys().copied().collect::<Vec<_>>()
        } else {
            if !matches!(stream,Term::Compound(ref f,ref a) if f.as_ref()=="$stream"&&a.len()==1&&matches!(a[0],Term::Const(n) if n>=0))
            {
                return Err(domain_error("stream", &stream));
            }
            vec![io.resolve(&stream)?]
        };
        let mut rows = Vec::new();
        for id in ids {
            let aliases = io
                .aliases
                .iter()
                .filter(|(_, v)| **v == id)
                .map(|(n, _)| n.clone())
                .collect::<Vec<_>>();
            let s = io.streams.get_mut(&id).unwrap();
            let mut props = vec![
                Term::str(if s.mode == Mode::Read {
                    "input"
                } else {
                    "output"
                }),
                Term::compound("mode", vec![Term::str(s.mode.name())]),
                Term::compound(
                    "type",
                    vec![Term::str(if s.binary { "binary" } else { "text" })],
                ),
                Term::compound(
                    "reposition",
                    vec![Term::str(if s.reposition { "true" } else { "false" })],
                ),
                Term::compound("eof_action", vec![Term::str(s.eof_action.name())]),
            ];
            if let Some(path) = &s.file_name {
                props.push(Term::compound("file_name", vec![Term::str(path.as_str())]));
            }
            // Do not probe stdin when querying an unrelated property.
            let needs_end = matches!(property, Term::Var(_))
                || matches!(&property,Term::Compound(f,_) if f.as_ref()=="end_of_stream");
            if needs_end && s.mode == Mode::Read {
                props.push(Term::compound(
                    "end_of_stream",
                    vec![Term::str(s.reported_end()?)],
                ));
            }
            let needs_position = matches!(property, Term::Var(_))
                || matches!(&property,Term::Compound(f,_) if f.as_ref()=="position");
            let position = if s.reposition && needs_position {
                Some(s.offset)
            } else {
                None
            };
            if let Some(offset) = position {
                let token = if let Some(token) = io.position_ids.get(&(id, offset)) {
                    *token
                } else {
                    let token = io.next_position;
                    io.next_position += 1;
                    io.positions.insert(token, (id, offset));
                    io.position_ids.insert((id, offset), token);
                    token
                };
                props.push(Term::compound(
                    "position",
                    vec![Term::compound(
                        "$stream_position",
                        vec![Term::Const(token as i64)],
                    )],
                ));
            }
            props.extend(
                aliases
                    .into_iter()
                    .map(|a| Term::compound("alias", vec![Term::str(a)])),
            );
            rows.extend(
                props
                    .into_iter()
                    .map(|p| vec![(args[0].clone(), stream_term(id)), (args[1].clone(), p)]),
            );
        }
        drop(io);
        self.alternatives(rows)
    }
}
fn validate_unit(t: &Term, binary: bool, character: bool, input: bool) -> Result<Option<u32>> {
    if matches!(t, Term::Var(_)) {
        return Err(instantiation());
    }
    if character {
        if input && matches!(t,Term::Str(s) if s.as_ref()=="end_of_file") {
            return Ok(None);
        }
        if let Term::Str(s) = t {
            let mut chars = s.chars();
            if let (Some(c), None) = (chars.next(), chars.next()) {
                return Ok(Some(c as u32));
            }
        }
        return Err(type_error(
            if input { "in_character" } else { "character" },
            t,
        ));
    }
    if binary {
        if let Term::Const(n) = t {
            if input && *n == -1 {
                return Ok(None);
            }
            if (0..=255).contains(n) {
                return Ok(Some(*n as u32));
            }
        }
        return Err(type_error(if input { "in_byte" } else { "byte" }, t));
    }
    let Term::Const(n) = t else {
        return Err(type_error("integer", t));
    };
    if input && *n == -1 {
        return Ok(None);
    }
    u32::try_from(*n)
        .ok()
        .and_then(char::from_u32)
        .map(|c| Some(c as u32))
        .ok_or_else(|| {
            representation(if input {
                "in_character_code"
            } else {
                "character_code"
            })
        })
}
