//! JSON objects use ordered Key=Value pairs. Strings are always data,
//! including strings that look like goals, numbers or JSON keywords.
use crate::library::{domain_error, error, instantiation, type_error, LibraryExt};
use crate::machine::{
    arithmetic::checked_integer, error_handling::MachineError, numeric::Float, term::Term,
};
use crate::{streams::helpers::make_list, Machine};
use serde_json::{Map, Value};

#[cfg(all(unix, feature = "network"))]
mod journal;

type Result<T> = std::result::Result<T, MachineError>;

pub(crate) fn supported(name: &str, arity: usize) -> bool {
    #[cfg(all(unix, feature = "network"))]
    if journal::supported(name, arity) {
        return true;
    }
    arity == 2 && matches!(name, "atom_json_term" | "json_encode" | "json_decode")
}

fn invalid(msg: &str) -> MachineError {
    error(Term::compound("json_error", vec![Term::str(msg)]))
}

pub(crate) fn atom(m: &Machine, t: &Term) -> Result<String> {
    match m.uf.resolve_ref(t) {
        Term::Str(s) => Ok(s.to_string()),
        Term::Var(_) => Err(instantiation()),
        other => Err(type_error("atom", other)),
    }
}

fn to_json(m: &Machine, t: &Term, depth: usize) -> Result<Value> {
    if depth > 64 {
        return Err(invalid("nesting exceeds 64"));
    }
    let t = m.uf.resolve_ref(t);
    match t {
        Term::Var(_) => Err(instantiation()),
        Term::Str(s) if s.as_ref() == "[]" => Ok(Value::Array(Vec::new())),
        Term::Str(s) => Ok(Value::String(s.to_string())),
        Term::Const(n) => Ok(Value::from(checked_integer(*n)?)),
        Term::Float(f) => Ok(Value::from(f.value())),
        Term::Compound(f, a) if f.as_ref() == "@" && a.len() == 1 => match atom(m, &a[0])?.as_str()
        {
            "true" => Ok(Value::Bool(true)),
            "false" => Ok(Value::Bool(false)),
            "null" => Ok(Value::Null),
            _ => Err(domain_error("json_constant", t)),
        },
        Term::Compound(f, a) if f.as_ref() == "string" && a.len() == 1 => {
            Ok(Value::String(atom(m, &a[0])?))
        }
        Term::Compound(f, a) if f.as_ref() == "json" && a.len() == 1 => {
            let mut obj = Map::new();
            for entry in m.prolog_list(&a[0])? {
                let pair = m.uf.resolve_ref(&entry);
                match pair {
                    Term::Compound(op, args) if op.as_ref() == "=" && args.len() == 2 => {
                        let key = atom(m, &args[0])?;
                        if obj.contains_key(&key) {
                            return Err(invalid("duplicate object key"));
                        }
                        obj.insert(key, to_json(m, &args[1], depth + 1)?);
                    }
                    Term::Var(_) => return Err(instantiation()),
                    _ => return Err(type_error("json_pair", pair)),
                }
            }
            Ok(Value::Object(obj))
        }
        Term::Compound(f, _) if f.as_ref() == "." => m
            .prolog_list(t)?
            .iter()
            .map(|x| to_json(m, x, depth + 1))
            .collect::<Result<Vec<_>>>()
            .map(Value::Array),
        _ => Err(type_error("json_value", t)),
    }
}

fn from_json(m: &mut Machine, v: Value, depth: usize) -> Result<Term> {
    if depth > 64 {
        return Err(invalid("nesting exceeds 64"));
    }
    Ok(match v {
        Value::Null => Term::compound("@", vec![Term::str("null")]),
        Value::Bool(b) => Term::compound("@", vec![Term::str(b.to_string())]),
        Value::Number(n) if n.is_f64() => Term::Float(Float::new(n.as_f64().unwrap())?),
        Value::Number(n) => Term::Const(checked_integer(
            n.as_i64().ok_or_else(|| invalid("integer out of range"))?,
        )?),
        Value::String(s) if s == "[]" => Term::compound("string", vec![Term::str(s)]),
        Value::String(s) => Term::str(s),
        Value::Array(values) => {
            let terms = values
                .into_iter()
                .map(|x| from_json(m, x, depth + 1))
                .collect::<Result<Vec<_>>>()?;
            make_list(m, terms.into_iter(), Term::str("[]"))?
        }
        Value::Object(obj) => {
            let mut pairs = Vec::with_capacity(obj.len());
            for (key, val) in obj {
                pairs.push(Term::compound(
                    "=",
                    vec![Term::str(key), from_json(m, val, depth + 1)?],
                ));
            }
            Term::compound(
                "json",
                vec![make_list(m, pairs.into_iter(), Term::str("[]"))?],
            )
        }
    })
}

pub(crate) fn encode(m: &Machine, t: &Term) -> Result<String> {
    if !m.term_acyclic(t) {
        return Err(invalid("cyclic term"));
    }
    serde_json::to_string(&to_json(m, t, 0)?).map_err(|e| invalid(&e.to_string()))
}
pub(crate) fn decode(m: &mut Machine, bytes: &[u8]) -> Result<Term> {
    let v = serde_json::from_slice(bytes).map_err(|e| invalid(&e.to_string()))?;
    from_json(m, v, 0)
}
pub(crate) fn execute(m: &mut Machine, name: &str, a: &[Term]) -> Result<()> {
    #[cfg(all(unix, feature = "network"))]
    if journal::supported(name, a.len()) {
        return journal::execute(m, name, a);
    }
    if name == "json_encode"
        || (name == "atom_json_term" && matches!(m.uf.resolve_ref(&a[0]), Term::Var(_)))
    {
        let i = usize::from(name == "atom_json_term");
        let text = encode(m, &a[i])?;
        m.unify(&a[1 - i], &Term::str(text))
    } else {
        let text = atom(m, &a[0])?;
        let value = decode(m, text.as_bytes())?;
        m.unify(&a[1], &value)
    }
}
