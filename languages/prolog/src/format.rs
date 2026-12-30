//! Format into a buffer before committing output to a stream or capture term.
use crate::library::{domain_error, error, instantiation, type_error, LibraryExt};
use crate::machine::{error_handling::MachineError, term::Term};
use crate::streams::{helpers::text_list, StreamsExt};
use crate::{term_io::format_term, text, Machine};

type Result<T> = std::result::Result<T, MachineError>;

fn invalid(message: &str) -> MachineError {
    error(Term::compound("format", vec![Term::str(message)]))
}

fn string(m: &Machine, term: &Term) -> Result<String> {
    match m.uf.resolve_ref(term) {
        Term::Str(s) if s.as_ref() != "[]" => Ok(s.to_string()),
        Term::Var(_) => Err(instantiation()),
        t => m
            .prolog_list(t)?
            .iter()
            .map(|x| match m.uf.resolve_ref(x) {
                c @ Term::Str(_) => text::character(c),
                n => text::code(n),
            })
            .collect(),
    }
}

fn integer(t: &Term) -> Result<i64> {
    match t {
        Term::Const(n) => Ok(*n),
        Term::Var(_) => Err(instantiation()),
        _ => Err(type_error("integer", t)),
    }
}

fn decimal(n: i64, places: usize, grouped: bool) -> String {
    let digits = format!("{:0width$}", n.unsigned_abs(), width = places + 1);
    let split = digits.len() - places;
    let mut s = String::new();
    if n < 0 {
        s.push('-');
    }
    for (i, c) in digits.chars().enumerate() {
        if i == split {
            s.push('.');
        } else if grouped && i > 0 && i < split && (split - i) % 3 == 0 {
            s.push(',');
        }
        s.push(c);
    }
    s
}

fn radix(n: i64, base: usize, upper: bool) -> Result<String> {
    if !(2..=36).contains(&base) {
        return Err(invalid("radix must be 2 through 36"));
    }
    let mut digits = Vec::new();
    let mut rest = n.unsigned_abs();
    loop {
        digits.push(char::from_digit((rest % base as u64) as u32, base as u32).unwrap());
        rest /= base as u64;
        if rest == 0 {
            break;
        }
    }
    if n < 0 {
        digits.push('-');
    }
    let mut s: String = digits.into_iter().rev().collect();
    if upper {
        s.make_ascii_uppercase();
    }
    Ok(s)
}

fn float(t: &Term, mode: char, precision: usize) -> Result<String> {
    // Rust formatting precision is represented by a u16. Leave space
    // for leading zeros when expanding small numbers in general format.
    if precision > u16::MAX as usize - 4 {
        return Err(invalid("precision too large"));
    }
    let x = match t {
        Term::Const(n) => *n as f64,
        Term::Float(f) => f.value(),
        Term::Var(_) => return Err(instantiation()),
        _ => return Err(type_error("number", t)),
    };
    if mode == 'f' {
        return Ok(format!("{x:.precision$}"));
    }
    let general = matches!(mode, 'g' | 'G');
    let places = if general {
        precision.saturating_sub(1)
    } else {
        precision
    };
    let sci = format!("{x:.places$e}");
    let (mantissa, exp) = sci.split_once('e').unwrap();
    let exponent: i32 = exp.parse().unwrap();
    let trim = |s: &str| {
        if s.contains('.') {
            s.trim_end_matches('0').trim_end_matches('.').to_string()
        } else {
            s.to_string()
        }
    };
    if general && (-4..=places as i32).contains(&exponent) {
        let count = (places as i32 - exponent) as usize;
        return Ok(trim(&format!("{x:.count$}")));
    }
    let e = if mode.is_uppercase() { 'E' } else { 'e' };
    let head = if general {
        trim(mantissa)
    } else {
        mantissa.to_string()
    };
    Ok(format!("{head}{e}{exponent:+03}"))
}

fn numeric(m: &mut Machine, arg: &Term) -> Result<Term> {
    if matches!(m.uf.resolve_ref(arg), Term::Compound(_, _)) {
        if !m.term_acyclic(arg) {
            return Err(type_error("evaluable", arg));
        }
        return Ok(m.eval_arith_term(arg)?.term());
    }
    Ok(m.uf.resolve(arg))
}

fn render(m: &mut Machine, control: &Term, values: &Term, initial: usize) -> Result<String> {
    let template = string(m, control)?;
    let args = match m.uf.resolve_ref(values) {
        Term::Var(_) => return Err(instantiation()),
        Term::Str(s) if s.as_ref() == "[]" => Vec::new(),
        Term::Compound(f, _) if f.as_ref() == "." => m.prolog_list(values)?,
        _ => vec![values.clone()],
    };
    let mut args = args.iter();
    let mut take = || args.next().ok_or_else(|| invalid("too few arguments"));
    let mut out = String::new();
    let mut chars = template.chars().peekable();
    let mut pads: Vec<(usize, char)> = Vec::new();
    let mut stop = 0usize;
    let column = |s: &str| match s.rsplit_once('\n') {
        Some((_, last)) => last.chars().count(),
        None => initial + s.chars().count(),
    };
    while let Some(c) = chars.next() {
        if c != '~' {
            out.push(c);
            continue;
        }
        let parameter = match chars.peek() {
            Some('*') => {
                chars.next();
                let t = m.uf.resolve_ref(take()?);
                Some(
                    usize::try_from(integer(t)?)
                        .map_err(|_| domain_error("not_less_than_zero", t))?,
                )
            }
            Some('`') => {
                chars.next();
                Some(chars.next().ok_or_else(|| invalid("missing character"))? as usize)
            }
            Some('0'..='9') => {
                let mut n = 0usize;
                while let Some(d) = chars.peek().and_then(|c| c.to_digit(10)) {
                    chars.next();
                    n = n
                        .checked_mul(10)
                        .and_then(|n| n.checked_add(d as usize))
                        .ok_or_else(|| invalid("parameter overflow"))?;
                }
                Some(n)
            }
            _ => None,
        };
        let op = chars
            .next()
            .ok_or_else(|| invalid("incomplete directive"))?;
        if parameter.is_some_and(|n| n > 1_000_000) {
            return Err(invalid("parameter too large"));
        }
        match op {
            '~' => out.push('~'),
            'n' | 'N' => {
                let count = parameter.unwrap_or(1);
                if op == 'N' && column(&out) == 0 {
                    continue;
                }
                out.extend(std::iter::repeat_n('\n', count));
            }
            't' => {
                let fill = char::from_u32(parameter.unwrap_or(32) as u32)
                    .ok_or_else(|| invalid("invalid padding character"))?;
                pads.push((out.len(), fill));
            }
            '|' | '+' => {
                let current = column(&out);
                stop = if op == '+' {
                    stop + parameter.unwrap_or(8)
                } else {
                    parameter.unwrap_or(current)
                };
                let spaces = stop.saturating_sub(current);
                if pads.is_empty() {
                    pads.push((out.len(), ' '));
                }
                let count = pads.len();
                for (i, (idx, c)) in pads.drain(..).enumerate().rev() {
                    let n = spaces / count + usize::from(i < spaces % count);
                    out.insert_str(idx, &c.to_string().repeat(n));
                }
            }
            'W' => out.push_str(&crate::term_io::format_with_options(m, take()?, take()?)?),
            'i' => {
                take()?;
            }
            'w' | 'p' | 'q' | 'k' => out.push_str(&format_term(m, take()?, op)?),
            's' => out.extend(
                string(m, take()?)?
                    .chars()
                    .take(parameter.unwrap_or(usize::MAX)),
            ),
            'a' => match m.uf.resolve_ref(take()?) {
                Term::Str(s) => out.push_str(s),
                Term::Var(_) => return Err(instantiation()),
                t => return Err(type_error("atom", t)),
            },
            'c' => out.extend(std::iter::repeat_n(
                text::code(m.uf.resolve_ref(take()?))?,
                parameter.unwrap_or(1),
            )),
            'd' | 'D' => out.push_str(&decimal(
                integer(&numeric(m, take()?)?)?,
                parameter.unwrap_or(0),
                op == 'D',
            )),
            'r' | 'R' => out.push_str(&radix(
                integer(&numeric(m, take()?)?)?,
                parameter.unwrap_or(8),
                op == 'R',
            )?),
            'f' | 'e' | 'E' | 'g' | 'G' => {
                out.push_str(&float(&numeric(m, take()?)?, op, parameter.unwrap_or(6))?)
            }
            _ => return Err(invalid(&format!("unsupported directive ~{op}"))),
        }
    }
    if args.next().is_some() {
        return Err(invalid("too many arguments"));
    }
    Ok(out)
}

pub(crate) fn execute(m: &mut Machine, args: &[Term]) -> Result<()> {
    let target = (args.len() == 3).then(|| m.uf.resolve(&args[0]));
    let body = &args[args.len() - 2..];
    if let Some(Term::Compound(f, a)) = &target {
        if matches!(
            (f.as_ref(), a.len()),
            ("atom" | "string", 1) | ("codes" | "chars", 1 | 2)
        ) {
            let s = render(m, &body[0], &body[1], 0)?;
            let tail = a.get(1).cloned().unwrap_or_else(|| Term::str("[]"));
            let value = match f.as_ref() {
                "codes" | "chars" => text_list(m, &s, tail, f.as_ref() == "chars")?,
                _ => Term::str(s),
            };
            return m.unify(&a[0], &value);
        }
    }
    let stream = m.term_io_stream(target.as_ref(), false)?;
    let s = render(
        m,
        &body[0],
        &body[1],
        crate::streams::helpers::column(m, &stream)?,
    )?;
    m.write_stream_text(&stream, &s)
}
