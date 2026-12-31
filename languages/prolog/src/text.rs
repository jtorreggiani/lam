//! Atom, character, and numeric text relations.
use super::library::{domain_error, error, instantiation, list, type_error};
use crate::library::LibraryExt;
use crate::machine::{error_handling::MachineError, term::Term};
use crate::runtime::RuntimeExt;
use crate::Machine;
#[cfg(feature = "markdown")]
mod markdown;

type Result<T> = std::result::Result<T, MachineError>;
pub(crate) fn supported(name: &str, arity: usize) -> bool {
    match name {
        "atom_length" | "atom_chars" | "atom_codes" | "number_chars" | "number_codes"
        | "char_code" | "terminal_text" => arity == 2,
        #[cfg(feature = "markdown")]
        "terminal_markdown" => arity == 2,
        #[cfg(feature = "markdown")]
        "terminal_markdown_chunk" => arity == 4,
        "atom_concat" | "atom_replace_many" => arity == 3,
        "sub_atom" => arity == 5,
        "atom_replace_once" => arity == 4,
        _ => false,
    }
}
fn atom(t: &Term) -> Result<&str> {
    match t {
        Term::Str(s) => Ok(s),
        Term::Var(_) => Err(instantiation()),
        _ => Err(type_error("atom", t)),
    }
}
pub(crate) fn hidden_control(c: char) -> bool {
    c.is_control()
        || matches!(c,
        '\u{061c}' | '\u{200b}'..='\u{200f}' | '\u{2028}'..='\u{202e}'
        | '\u{2066}'..='\u{2069}' | '\u{feff}')
}
fn terminal_text(text: &str) -> String {
    let mut output = String::with_capacity(text.len());
    for c in text.chars() {
        if hidden_control(c) && !matches!(c, '\n' | '\t') {
            output.extend(c.escape_unicode());
        } else {
            output.push(c);
        }
    }
    output
}
fn unique_position(source: &str, old: &str, value: &Term) -> Result<usize> {
    // rfind also catches overlapping matches.
    match source.find(old) {
        Some(i) if !old.is_empty() && Some(i) == source.rfind(old) => Ok(i),
        _ => Err(domain_error("unique_substring", value)),
    }
}
pub(crate) fn character(t: &Term) -> Result<char> {
    let s = match t {
        Term::Str(s) => s,
        Term::Var(_) => return Err(instantiation()),
        _ => return Err(type_error("character", t)),
    };
    let mut chars = s.chars();
    match (chars.next(), chars.next()) {
        (Some(c), None) => Ok(c),
        _ => Err(type_error("character", t)),
    }
}
pub(crate) fn code(t: &Term) -> Result<char> {
    match t {
        Term::Var(_) => Err(instantiation()),
        Term::Const(n) => u32::try_from(*n)
            .ok()
            .and_then(char::from_u32)
            .ok_or_else(|| {
                error(Term::compound(
                    "representation_error",
                    vec![Term::str("character_code")],
                ))
            }),
        _ => Err(type_error("integer", t)),
    }
}
fn natural(t: &Term) -> Result<Option<usize>> {
    match t {
        Term::Var(_) => Ok(None),
        Term::Const(n) if *n >= 0 => Ok(Some(*n as usize)),
        Term::Const(_) => Err(domain_error("not_less_than_zero", t)),
        _ => Err(type_error("integer", t)),
    }
}
pub(crate) trait TextExt {
    fn alternatives(&mut self, rows: Vec<Vec<(Term, Term)>>) -> Result<()>;
    fn number_text(&mut self, args: &[Term], codes: bool) -> Result<()>;
    fn text_library(&mut self, name: &str, args: &[Term]) -> Result<()>;
}
impl TextExt for Machine {
    fn alternatives(&mut self, rows: Vec<Vec<(Term, Term)>>) -> Result<()> {
        let mut branches = Vec::new();
        for row in rows {
            let mut conjunction = Term::str("true");
            for (a, b) in row.into_iter().rev() {
                conjunction =
                    Term::compound(",", vec![Term::compound("=", vec![a, b]), conjunction]);
            }
            branches.push(conjunction);
        }
        let mut goal = Term::str("fail");
        for branch in branches.into_iter().rev() {
            goal = Term::compound(";", vec![branch, goal]);
        }
        self.invoke_prolog(vec![goal])
    }
    /// A complete character/code list selects parsing, independently of whether
    /// Number is bound. Otherwise a bound Number selects output unification.
    fn number_text(&mut self, args: &[Term], codes: bool) -> Result<()> {
        let number = self.uf.resolve(&args[0]);
        if !matches!(number, Term::Var(_) | Term::Const(_) | Term::Float(_)) {
            return Err(type_error("number", &number));
        }
        let mut cursor = &args[1];
        let mut seen = std::collections::HashSet::new();
        let mut complete = true;
        let mut text = String::new();
        loop {
            match self.uf.resolve_ref(cursor) {
                Term::Var(_) => {
                    complete = false;
                    break;
                }
                Term::Str(s) if s.as_ref() == "[]" => break,
                Term::Compound(f, a) if f.as_ref() == "." && a.len() == 2 => {
                    if !seen.insert(a.as_ptr()) {
                        return Err(type_error("list", &args[1]));
                    }
                    let head = self.uf.resolve_ref(&a[0]);
                    if matches!(head, Term::Var(_)) {
                        complete = false;
                    } else {
                        text.push(if codes { code(head)? } else { character(head)? });
                    }
                    cursor = &a[1];
                }
                _ => return Err(type_error("list", &args[1])),
            }
        }
        if complete {
            let parsed = match super::parser::parse_number_text(&text) {
                Ok(super::ast::Term::Number(n)) => Term::Const(n),
                Ok(super::ast::Term::Float(n)) => Term::Float(n),
                Err(e) => return Err(e.into_input_error("number".into())),
                Ok(_) => unreachable!("numeric entry point only produces numbers"),
            };
            return self.unify(&args[0], &parsed);
        }
        let spelling = match number {
            Term::Const(n) => n.to_string(),
            Term::Float(n) => n.to_string(),
            _ => return Err(instantiation()),
        };
        let output = list(spelling.chars().map(|c| {
            if codes {
                Term::Const(c as i64)
            } else {
                Term::str(c.to_string())
            }
        }));
        self.unify(&args[1], &output)
    }
    fn text_library(&mut self, name: &str, args: &[Term]) -> Result<()> {
        let values: Vec<_> = args.iter().map(|a| self.uf.resolve(a)).collect();
        match name {
            "atom_length" => {
                let n = atom(&values[0])?.chars().count();
                natural(&values[1])?;
                self.unify(&args[1], &Term::Const(n as i64))
            }
            "char_code" => {
                if matches!(values[0], Term::Var(_)) {
                    let c = code(&values[1])?;
                    self.unify(&args[0], &Term::str(c.to_string()))
                } else {
                    let c = character(&values[0])?;
                    if !matches!(values[1], Term::Var(_)) {
                        code(&values[1])?;
                    }
                    self.unify(&args[1], &Term::Const(c as i64))
                }
            }
            "number_codes" | "number_chars" => self.number_text(args, name.ends_with("codes")),
            "atom_codes" | "atom_chars" => {
                let codes = name.ends_with("codes");
                if !matches!(values[0], Term::Var(_)) {
                    let text = atom(&values[0])?.to_string();
                    // Validate instantiated list elements, while allowing an open output tail.
                    let mut cursor = &args[1];
                    let mut seen = std::collections::HashSet::new();
                    loop {
                        match self.uf.resolve_ref(cursor) {
                            Term::Var(_) => break,
                            Term::Str(s) if s.as_ref() == "[]" => break,
                            Term::Compound(f, a) if f.as_ref() == "." && a.len() == 2 => {
                                if !seen.insert(a.as_ptr()) {
                                    return Err(type_error("list", &values[1]));
                                }
                                let head = self.uf.resolve_ref(&a[0]);
                                if !matches!(head, Term::Var(_)) {
                                    if codes {
                                        code(head)?;
                                    } else {
                                        character(head)?;
                                    }
                                }
                                cursor = &a[1];
                            }
                            _ => return Err(type_error("list", &values[1])),
                        }
                    }
                    let result = list(text.chars().map(|c| {
                        if codes {
                            Term::Const(c as i64)
                        } else {
                            Term::str(c.to_string())
                        }
                    }));
                    self.unify(&args[1], &result)
                } else {
                    let items = self.prolog_list(&args[1])?;
                    let mut text = String::new();
                    for item in items {
                        let t = self.uf.resolve(&item);
                        text.push(if codes { code(&t)? } else { character(&t)? });
                    }
                    let result = Term::str(text);
                    self.unify(&args[0], &result)
                }
            }
            "atom_concat" => {
                for t in &values {
                    if !matches!(t, Term::Var(_)) {
                        atom(t)?;
                    }
                }
                if let (Term::Str(a), Term::Str(b)) = (&values[0], &values[1]) {
                    return self.unify(&args[2], &Term::str(format!("{a}{b}")));
                }
                let whole = atom(&values[2])?;
                let mut rows = Vec::new();
                for index in whole
                    .char_indices()
                    .map(|(i, _)| i)
                    .chain(std::iter::once(whole.len()))
                {
                    let (a, b) = whole.split_at(index);
                    if matches!(&values[0],Term::Str(s) if s.as_ref()!=a)
                        || matches!(&values[1],Term::Str(s) if s.as_ref()!=b)
                    {
                        continue;
                    }
                    rows.push(vec![
                        (args[0].clone(), Term::str(a)),
                        (args[1].clone(), Term::str(b)),
                    ]);
                }
                self.alternatives(rows)
            }
            "terminal_text" => {
                let output = terminal_text(atom(&values[0])?);
                self.unify(&args[1], &Term::str(output))
            }
            #[cfg(feature = "markdown")]
            "terminal_markdown_chunk" => {
                let Some((rest, display)) = markdown::chunk(atom(&values[0])?, atom(&values[1])?)
                else {
                    return Err(MachineError::UnificationFailed(String::new()));
                };
                self.unify(&args[2], &Term::str(rest))?;
                self.unify(&args[3], &Term::str(display))
            }
            #[cfg(feature = "markdown")]
            "terminal_markdown" => {
                let source = atom(&values[0])?;
                let Some(output) = markdown::for_stdout(source) else {
                    return Err(MachineError::UnificationFailed(String::new()));
                };
                self.unify(&args[1], &Term::str(output))
            }
            "atom_replace_many" => {
                let source = atom(&values[0])?;
                let edits = self.prolog_list(&values[1])?;
                if edits.is_empty() || edits.len() > 64 {
                    return Err(domain_error("one_to_64_edits", &values[1]));
                }
                // Locate every match in the original, before inserting any
                // replacement text. One edit cannot change another's target.
                let mut spans = Vec::new();
                for edit in &edits {
                    let pair = match self.uf.resolve_ref(edit) {
                        Term::Compound(f, a) if f.as_ref() == "replace" && a.len() == 2 => a,
                        _ => return Err(type_error("replacement", edit)),
                    };
                    let target = self.uf.resolve_ref(&pair[0]);
                    let old = atom(target)?;
                    let start = unique_position(source, old, target)?;
                    spans.push((
                        start,
                        start + old.len(),
                        atom(self.uf.resolve_ref(&pair[1]))?,
                    ));
                }
                spans.sort_unstable_by_key(|s| s.0);
                let mut output = String::new();
                let mut cursor = 0;
                for (start, end, new) in spans {
                    if start < cursor {
                        return Err(domain_error("non_overlapping_edits", &values[1]));
                    }
                    output.push_str(&source[cursor..start]);
                    output.push_str(new);
                    cursor = end;
                }
                output.push_str(&source[cursor..]);
                self.unify(&args[2], &Term::str(output))
            }
            "atom_replace_once" => {
                let source = atom(&values[0])?;
                let old = atom(&values[1])?;
                let new = atom(&values[2])?;
                unique_position(source, old, &values[1])?;
                self.unify(&args[3], &Term::str(source.replacen(old, new, 1)))
            }
            "sub_atom" => {
                let whole = atom(&values[0])?;
                let before = natural(&values[1])?;
                let length = natural(&values[2])?;
                let after = natural(&values[3])?;
                if !matches!(values[4], Term::Var(_)) {
                    atom(&values[4])?;
                }
                let positions: Vec<_> = whole
                    .char_indices()
                    .map(|(i, _)| i)
                    .chain(std::iter::once(whole.len()))
                    .collect();
                let n = positions.len() - 1;
                let mut rows = Vec::new();
                for b in 0..=n {
                    if before.is_some_and(|x| x != b) {
                        continue;
                    }
                    for len in 0..=n - b {
                        let a = n - b - len;
                        if length.is_some_and(|x| x != len) || after.is_some_and(|x| x != a) {
                            continue;
                        }
                        let sub = &whole[positions[b]..positions[b + len]];
                        if matches!(&values[4],Term::Str(s) if s.as_ref()!=sub) {
                            continue;
                        }
                        rows.push(vec![
                            (args[1].clone(), Term::Const(b as i64)),
                            (args[2].clone(), Term::Const(len as i64)),
                            (args[3].clone(), Term::Const(a as i64)),
                            (args[4].clone(), Term::str(sub)),
                        ]);
                    }
                }
                self.alternatives(rows)
            }
            _ => unreachable!(),
        }
    }
}
