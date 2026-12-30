//! Stream term I/O. Reader settings are sampled at each call; I/O effects
//! persist on failure, while newly read variables use the ordinary binding trail.
use super::{
    ast,
    library::{domain_error, error, instantiation, list},
};
use crate::library::LibraryExt;
use crate::machine::{error_handling::MachineError, term::Term};
use crate::streams::StreamsExt;
use crate::Machine;
use std::collections::HashMap;
type Result<T> = std::result::Result<T, MachineError>;
pub(crate) fn supported(name: &str, arity: usize) -> bool {
    match name {
        "read" | "writeq" | "write_canonical" => arity == 1 || arity == 2,
        "write" => arity == 2,
        "writeln" => arity == 1 || arity == 2,
        "read_term" | "write_term" => arity == 2 || arity == 3,
        _ => false,
    }
}
fn syntax(message: impl Into<String>) -> MachineError {
    error(Term::compound(
        "syntax_error",
        vec![Term::str(message.into())],
    ))
}
fn graphic(c: char) -> bool {
    "#$&*+-./:<=>?@^~\\".contains(c)
}
#[derive(Default, Clone, Copy)]
struct WriteOptions {
    quoted: bool,
    ignore_ops: bool,
    numbervars: bool,
}
#[derive(Default)]
struct Variables {
    names: HashMap<String, usize>,
    entries: Vec<(String, Term, usize)>,
}
impl Variables {
    fn convert(&mut self, m: &mut Machine, ast: ast::Term) -> Term {
        match ast {
            ast::Term::Var(name) => {
                if name != "_" {
                    if let Some(&i) = self.names.get(&name) {
                        self.entries[i].2 += 1;
                        return self.entries[i].1.clone();
                    }
                }
                let variable = Term::Var(m.next_var);
                m.next_var += 1;
                if name != "_" {
                    self.names.insert(name.clone(), self.entries.len());
                }
                self.entries.push((name, variable.clone(), 1));
                variable
            }
            ast::Term::Atom(a) => Term::str(a),
            ast::Term::Number(n) => Term::Const(n),
            ast::Term::Float(n) => Term::Float(n),
            ast::Term::Compound(f, a) => Term::compound(
                f,
                a.into_iter()
                    .map(|t| self.convert(m, t))
                    .collect::<Vec<_>>(),
            ),
        }
    }
}
pub(crate) trait TermIoExt {
    fn term_io_library(&mut self, name: &str, args: &[Term]) -> Result<()>;
    fn write_variable_names(&self, names: &Term, option: &Term) -> Result<HashMap<usize, String>>;
    fn read_term_text(&self, stream: &Term) -> Result<Option<String>>;
}
impl TermIoExt for Machine {
    fn term_io_library(&mut self, name: &str, args: &[Term]) -> Result<()> {
        let reading = name.starts_with("read");
        let has_options = name.ends_with("_term");
        let explicit = args.len() == if has_options { 3 } else { 2 };
        let term = &args[usize::from(explicit)];
        let mut read_options = Vec::new();
        let (write_options, variable_names) = if name == "write_term" {
            writer_options(self, args.last().unwrap())?
        } else {
            (
                WriteOptions {
                    quoted: matches!(name, "writeq" | "write_canonical"),
                    ignore_ops: name == "write_canonical",
                    numbervars: matches!(name, "writeq" | "write" | "writeln"),
                },
                HashMap::new(),
            )
        };
        if name == "read_term" {
            for (key, value, option) in options(self, args.last().unwrap(), "read_option")? {
                if !matches!(key.as_str(), "variables" | "variable_names" | "singletons") {
                    return Err(domain_error("read_option", &option));
                }
                read_options.push((key, value));
            }
        }
        let stream = self.term_io_stream(if explicit { Some(&args[0]) } else { None }, reading)?;
        if !reading {
            let mut text = render(self, term, write_options, &variable_names)?;
            if name == "writeln" {
                text.push('\n');
            }
            return self.write_stream_text(&stream, &text);
        }
        let text = self.read_term_text(&stream)?;
        let mut variables = Variables::default();
        let value = if let Some(text) = text {
            let quotes = match self.host.flags.get("double_quotes") {
                Some(Term::Str(s)) => s.as_ref(),
                _ => "codes",
            };
            let ast = super::parser::parse_term_in_context(&text, &self.host.operators, quotes)
                .map_err(|e| {
                    let detail = format!("{e:?}");
                    e.into_input_error(detail)
                })?;
            variables.convert(self, ast)
        } else {
            Term::str("end_of_file")
        };
        self.unify(term, &value)?;
        for (name, target) in read_options {
            let items = variables.entries.iter().filter_map(|(n, v, count)| {
                if name == "variables" {
                    Some(v.clone())
                } else if n != "_" && (name != "singletons" || *count == 1) {
                    Some(Term::compound("=", vec![Term::str(n.as_str()), v.clone()]))
                } else {
                    None
                }
            });
            self.unify(&target, &list(items))?;
        }
        Ok(())
    }
    // Validate without unification: naming must not bind any supplied variables.
    fn write_variable_names(&self, names: &Term, option: &Term) -> Result<HashMap<usize, String>> {
        let entries = self.prolog_list(names).map_err(|e| {
            if matches!(&e, MachineError::Exception(Term::Compound(_, a))
                if matches!(a.first(), Some(Term::Str(s)) if s.as_ref() == "instantiation_error"))
            {
                e
            } else {
                domain_error("write_option", option)
            }
        })?;
        let mut result = HashMap::new();
        for entry in entries {
            let entry = self.uf.resolve(&entry);
            if matches!(entry, Term::Var(_)) {
                return Err(instantiation());
            }
            let Term::Compound(f, a) = entry else {
                return Err(domain_error("write_option", option));
            };
            if f.as_ref() != "=" || a.len() != 2 {
                return Err(domain_error("write_option", option));
            }
            let name = self.uf.resolve(&a[0]);
            if matches!(name, Term::Var(_)) {
                return Err(instantiation());
            }
            let Term::Str(name) = name else {
                return Err(domain_error("write_option", option));
            };
            if let Term::Var(id) = self.uf.resolve(&a[1]) {
                result.entry(id).or_insert_with(|| name.to_string());
            }
        }
        Ok(result)
    }
    fn read_term_text(&self, stream: &Term) -> Result<Option<String>> {
        let enabled = matches!(self.host.flags.get("char_conversion"), Some(Term::Str(s)) if s.as_ref()=="on");
        scan_term(
            |mode| self.term_reader_char(stream, mode),
            false,
            if enabled {
                Some(&self.host.char_conversion)
            } else {
                None
            },
        )
    }
}

fn options(m: &Machine, args: &Term, kind: &str) -> Result<Vec<(String, Term, Term)>> {
    m.prolog_list(args)?
        .into_iter()
        .map(|t| {
            let option = m.uf.resolve(&t);
            match &option {
                Term::Var(_) => Err(instantiation()),
                Term::Compound(f, a) if a.len() == 1 => Ok((f.to_string(), a[0].clone(), option)),
                _ => Err(domain_error(kind, &option)),
            }
        })
        .collect()
}

fn writer_options(m: &Machine, args: &Term) -> Result<(WriteOptions, HashMap<usize, String>)> {
    let mut names = HashMap::new();
    let mut flags = WriteOptions::default();
    for (key, value, option) in options(m, args, "write_option")? {
        let flag = match key.as_str() {
            "variable_names" => {
                names = m.write_variable_names(&value, &option)?;
                continue;
            }
            "quoted" => &mut flags.quoted,
            "ignore_ops" => &mut flags.ignore_ops,
            "numbervars" => &mut flags.numbervars,
            _ => return Err(domain_error("write_option", &option)),
        };
        *flag = match m.uf.resolve_ref(&value) {
            Term::Var(_) => return Err(instantiation()),
            Term::Str(s) if s.as_ref() == "true" => true,
            Term::Str(s) if s.as_ref() == "false" => false,
            _ => return Err(domain_error("write_option", &option)),
        };
    }
    Ok((flags, names))
}

pub(crate) fn format_with_options(m: &Machine, term: &Term, args: &Term) -> Result<String> {
    let (options, names) = writer_options(m, args)?;
    render(m, term, options, &names)
}

pub(crate) fn format_term(m: &Machine, term: &Term, directive: char) -> Result<String> {
    render(
        m,
        term,
        WriteOptions {
            quoted: matches!(directive, 'q' | 'k'),
            ignore_ops: directive == 'k',
            numbervars: directive != 'k',
        },
        &HashMap::new(),
    )
}

fn render(
    m: &Machine,
    term: &Term,
    write_options: WriteOptions,
    variable_names: &HashMap<usize, String>,
) -> Result<String> {
    // Detect cycles before recursive rendering and before any output.
    if !m.term_acyclic(term) {
        return Err(error(Term::compound(
            "representation_error",
            vec![Term::str("cyclic_term")],
        )));
    }
    Writer {
        resolve: |t: &Term| m.uf.resolve(t),
        operators: &m.host.operators,
        variable_names: Some(variable_names),
    }
    .render_term(term, write_options, 1200, 0)
}

/// Heap terms have already been dereferenced; use the same standard formatter.
pub(crate) fn write_heap_term(
    term: &Term,
    operators: &super::operators::Operators,
) -> Result<String> {
    Writer {
        resolve: |t: &Term| t.clone(),
        operators,
        variable_names: None,
    }
    .render_term(
        term,
        WriteOptions {
            numbervars: true,
            ..Default::default()
        },
        1200,
        0,
    )
}
struct Writer<'a, F> {
    resolve: F,
    operators: &'a super::operators::Operators,
    variable_names: Option<&'a HashMap<usize, String>>,
}
impl<F: Fn(&Term) -> Term> Writer<'_, F> {
    fn render_term(
        &self,
        term: &Term,
        options: WriteOptions,
        context: u16,
        depth: usize,
    ) -> Result<String> {
        if depth > 256 {
            return Err(error(Term::compound(
                "resource_error",
                vec![Term::str("finite_memory")],
            )));
        }
        let value = (self.resolve)(term);
        let atom = |name: &str| {
            let plain = name == "[]"
                || name == "!"
                || (name.chars().next().is_some_and(|c| c.is_ascii_lowercase())
                    && name.chars().all(|c| c.is_ascii_alphanumeric() || c == '_'));
            if options.quoted && !plain {
                super::strings::quote(name, '\'')
            } else {
                name.to_string()
            }
        };
        match value {
            Term::Var(id) => Ok(self
                .variable_names
                .and_then(|names| names.get(&id))
                .cloned()
                .unwrap_or_else(|| format!("_G{id}"))),
            Term::Str(s) => {
                let text = atom(&s);
                if !options.ignore_ops
                    && context < 1200
                    && self.operators.0.contains_key(s.as_ref())
                {
                    Ok(format!("({text})"))
                } else {
                    Ok(text)
                }
            }
            Term::Const(n) => Ok(if n < 0 && context < 200 {
                format!("({n})")
            } else {
                n.to_string()
            }),
            Term::Float(n) => {
                let text = n.to_string();
                Ok(if n.value() < 0.0 && context < 200 {
                    format!("({text})")
                } else {
                    text
                })
            }
            Term::Compound(f, args) => {
                if options.numbervars && f.as_ref() == "$VAR" && args.len() == 1 {
                    if let Term::Const(n) = (self.resolve)(&args[0]) {
                        if n >= 0 {
                            return Ok(format!(
                                "{}{}",
                                char::from(b'A' + (n % 26) as u8),
                                if n < 26 {
                                    String::new()
                                } else {
                                    (n / 26).to_string()
                                }
                            ));
                        }
                    }
                }
                if !options.ignore_ops && f.as_ref() == "." && args.len() == 2 {
                    let mut items = Vec::new();
                    let mut tail = term.clone();
                    loop {
                        match (self.resolve)(&tail) {
                            Term::Compound(f, a) if f.as_ref() == "." && a.len() == 2 => {
                                items.push(self.render_term(&a[0], options, 999, depth + 1)?);
                                tail = a[1].clone();
                            }
                            Term::Str(s) if s.as_ref() == "[]" => {
                                return Ok(format!("[{}]", items.join(", ")))
                            }
                            _ => {
                                return Ok(format!(
                                    "[{}|{}]",
                                    items.join(", "),
                                    self.render_term(&tail, options, 999, depth + 1)?
                                ))
                            }
                        }
                    }
                }
                if !options.ignore_ops && f.as_ref() == "{}" && args.len() == 1 {
                    return Ok(format!(
                        "{{{}}}",
                        self.render_term(&args[0], options, 1200, depth + 1)?
                    ));
                }
                if !options.ignore_ops {
                    if let Some((p, s)) = self.operators.0.get(f.as_ref()).and_then(|ops| {
                        ops.iter().find(|(_, s)| {
                            if args.len() == 1 {
                                s.len() == 2
                            } else {
                                args.len() == 2 && s.len() == 3
                            }
                        })
                    }) {
                        let name = if matches!(f.as_ref(), "," | "|") {
                            f.to_string()
                        } else {
                            atom(&f)
                        };
                        let text = if s.starts_with('f') {
                            let mut operand = self.render_term(
                                &args[0],
                                options,
                                if s == "fx" { p - 1 } else { *p },
                                depth + 1,
                            )?;
                            if f.as_ref() == "-" {
                                if matches!((self.resolve)(&args[0]), Term::Const(n) if n >= 0)
                                    || matches!((self.resolve)(&args[0]), Term::Float(n) if n.value() >= 0.0)
                                {
                                    operand = format!("({operand})");
                                }
                                if let Term::Compound(inner, a) = (self.resolve)(&args[0]) {
                                    let infix_or_postfix = self
                                        .operators
                                        .0
                                        .get(inner.as_ref())
                                        .and_then(|ops| {
                                            ops.iter().find(|(_, spec)| {
                                                (a.len() == 1 && spec.len() == 2)
                                                    || (a.len() == 2 && spec.len() == 3)
                                            })
                                        })
                                        .is_some_and(|(_, spec)| !spec.starts_with('f'));
                                    if infix_or_postfix {
                                        operand = format!("({operand})");
                                    }
                                }
                            }
                            format!("{name} {operand}")
                        } else if s.ends_with('f') {
                            format!(
                                "{} {name}",
                                self.render_term(
                                    &args[0],
                                    options,
                                    if s == "xf" { p - 1 } else { *p },
                                    depth + 1
                                )?
                            )
                        } else {
                            let left = self.render_term(
                                &args[0],
                                options,
                                if s.starts_with('x') { p - 1 } else { *p },
                                depth + 1,
                            )?;
                            let right = self.render_term(
                                &args[1],
                                options,
                                if s.ends_with('x') { p - 1 } else { *p },
                                depth + 1,
                            )?;
                            if name == "-"
                                && left.chars().last().is_some_and(|c| !graphic(c))
                                && right.chars().next().is_some_and(|c| !graphic(c))
                            {
                                format!("{left}-{right}")
                            } else {
                                format!("{left} {name} {right}")
                            }
                        };
                        return Ok(if *p > context {
                            format!("({text})")
                        } else {
                            text
                        });
                    }
                }
                let values = args
                    .iter()
                    .map(|t| self.render_term(t, options, 999, depth + 1))
                    .collect::<Result<Vec<_>>>()?;
                let functor = if options.quoted && f.as_ref() == "[]" {
                    super::strings::quote(&f, '\'')
                } else {
                    atom(&f)
                };
                Ok(format!("{}({})", functor, values.join(", ")))
            }
            other => Err(domain_error("prolog_term", &other)),
        }
    }
}

/// Shared source/stream scanner. Mode 0 consumes, 1 peeks, 2 peeks one ahead.
pub(crate) fn scan_term<F: FnMut(usize) -> Result<Option<char>>>(
    read: F,
    source_layout_extension: bool,
    conversion: Option<&std::collections::BTreeMap<char, char>>,
) -> Result<Option<String>> {
    TermReader {
        read,
        conversion,
        source_layout_extension,
    }
    .read_term_text()
}
struct TermReader<'a, F> {
    read: F,
    source_layout_extension: bool,
    conversion: Option<&'a std::collections::BTreeMap<char, char>>,
}
impl<F: FnMut(usize) -> Result<Option<char>>> TermReader<'_, F> {
    fn raw(&mut self, mode: usize) -> Result<Option<char>> {
        (self.read)(mode)
    }
    fn converted(&mut self, mode: usize) -> Result<Option<char>> {
        Ok(self.raw(mode)?.map(|c| {
            self.conversion
                .and_then(|m| m.get(&c))
                .copied()
                .unwrap_or(c)
        }))
    }
    fn required_char(&mut self) -> Result<char> {
        self.raw(0)?.ok_or_else(|| syntax("unexpected_end_of_file"))
    }
    // Consume the remainder of an escape without interpreting it. In particular,
    // the terminator of a numeric escape must not escape the closing quote.
    fn read_escape_text(&mut self, text: &mut String) -> Result<()> {
        let c = self.required_char()?;
        text.push(c);
        if c == 'x' || matches!(c, '0'..='7') {
            loop {
                let c = self.required_char()?;
                text.push(c);
                if c == '\\' {
                    break;
                }
            }
        }
        Ok(())
    }
    fn read_term_text(&mut self) -> Result<Option<String>> {
        let mut text = String::new();
        let mut previous_graphic = false;
        loop {
            let Some(c) = self.converted(0)? else {
                return if text.trim().is_empty() {
                    Ok(None)
                } else {
                    Err(syntax("unexpected_end_of_file"))
                };
            };
            if c == '%' {
                loop {
                    match self.converted(0)? {
                        Some('\n') => break,
                        Some(_) => {}
                        None => {
                            return if text.trim().is_empty() {
                                Ok(None)
                            } else {
                                Err(syntax("unexpected_end_of_file"))
                            }
                        }
                    }
                }
                text.push(' ');
                previous_graphic = false;
                continue;
            }
            if c == '/' && self.converted(1)? == Some('*') {
                self.required_char()?;
                let mut star = false;
                loop {
                    let c = self
                        .converted(0)?
                        .ok_or_else(|| syntax("unexpected_end_of_file"))?;
                    if star && c == '/' {
                        break;
                    }
                    star = c == '*';
                }
                text.push(' ');
                previous_graphic = false;
                continue;
            }
            if c == '\'' || c == '"' {
                let char_code = c == '\''
                    && !(self.raw(1)? == Some('\'') && self.raw(2)? != Some('\''))
                    && !(self.raw(1)? == Some('\\') && self.raw(2)? == Some('\n'))
                    && text.ends_with('0')
                    && text
                        .chars()
                        .rev()
                        .nth(1)
                        .is_none_or(|c| !c.is_alphanumeric() && c != '_');
                text.push(c);
                if char_code {
                    let c = self.required_char()?;
                    text.push(c);
                    if c == '\\' {
                        self.read_escape_text(&mut text)?;
                    } else if c == '\'' {
                        // A quote character code contains two quotes after 0'.
                        text.push(self.required_char()?);
                    }
                } else {
                    loop {
                        let next = self.required_char()?;
                        text.push(next);
                        if next == '\\' {
                            self.read_escape_text(&mut text)?;
                        } else if next == c {
                            if self.raw(1)? == Some(c) {
                                text.push(self.required_char()?);
                            } else {
                                break;
                            }
                        }
                    }
                }
                previous_graphic = false;
                continue;
            }
            if c == '.' && !previous_graphic {
                let next = self.converted(1)?;
                if (self.source_layout_extension
                    && next.is_some_and(|c| !c.is_ascii_digit() && !graphic(c)))
                    || next.is_none_or(|c| c.is_whitespace() || c == '%')
                    || (next == Some('/') && self.converted(2)? == Some('*'))
                {
                    if text.trim().is_empty() {
                        return Err(syntax("empty_term"));
                    }
                    return Ok(Some(text));
                }
            }
            previous_graphic = graphic(c);
            text.push(c);
        }
    }
}

pub trait FormatExt {
    fn format_prolog_term(term: &Term) -> String;
}
impl FormatExt for Machine {
    /// Formats a (deep-resolved) term in Prolog surface syntax: lists print as
    /// `[a, b|T]`, the binary `-` compound as `a-b`, unbound variables as `_Gn`.
    fn format_prolog_term(term: &Term) -> String {
        match term {
            Term::Const(n) => format!("{}", n),
            Term::Str(s) => s.to_string(),
            Term::Var(id) => format!("_G{}", id),
            Term::Compound(f, args) if &**f == "." && args.len() == 2 => {
                let mut items = Vec::new();
                let mut tail = term;
                loop {
                    match tail {
                        Term::Compound(f, args) if &**f == "." && args.len() == 2 => {
                            items.push(Self::format_prolog_term(&args[0]));
                            tail = &args[1];
                        }
                        Term::Str(s) if &**s == "[]" => {
                            return format!("[{}]", items.join(", "));
                        }
                        other => {
                            return format!(
                                "[{}|{}]",
                                items.join(", "),
                                Self::format_prolog_term(other)
                            );
                        }
                    }
                }
            }
            Term::Compound(f, args) if &**f == "-" && args.len() == 2 => {
                format!(
                    "{}-{}",
                    Self::format_prolog_term(&args[0]),
                    Self::format_prolog_term(&args[1])
                )
            }
            Term::Compound(f, args) => {
                let rendered: Vec<String> = args.iter().map(Self::format_prolog_term).collect();
                format!("{}({})", f, rendered.join(", "))
            }
            other => format!("{}", other),
        }
    }
}
