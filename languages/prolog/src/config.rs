//! Processor flags and operator declarations. Changes are non-backtrackable.
use super::library::{domain_error, error, instantiation, type_error};
use crate::database::DatabaseExt;
use crate::library::LibraryExt;
use crate::machine::{error_handling::MachineError, term::Term};
use crate::runtime::RuntimeExt;
use crate::streams::StreamsExt;
use crate::text::TextExt;
use crate::Machine;
use std::collections::BTreeMap;
type Result<T> = std::result::Result<T, MachineError>;
pub(crate) fn defaults() -> BTreeMap<String, Term> {
    [
        ("bounded", Term::str("true")),
        (
            "max_integer",
            Term::Const(crate::machine::arithmetic::MAX_INTEGER),
        ),
        (
            "min_integer",
            Term::Const(crate::machine::arithmetic::MIN_INTEGER),
        ),
        ("integer_rounding_function", Term::str("toward_zero")),
        ("max_arity", Term::Const(65535)),
        ("char_conversion", Term::str("off")),
        ("debug", Term::str("off")),
        ("double_quotes", Term::str("codes")),
        ("unknown", Term::str("error")),
    ]
    .into_iter()
    .map(|(k, v)| (k.into(), v))
    .collect()
}
pub(crate) fn supported(n: &str, a: usize) -> bool {
    match n {
        "halt" => a <= 1,
        "op" | "current_op" => a == 3,
        "current_prolog_flag"
        | "set_prolog_flag"
        | "char_conversion"
        | "current_char_conversion" => a == 2,
        "initialization" | "multifile" | "discontiguous" => a == 1,
        _ => false,
    }
}
impl super::Prolog {
    pub(crate) fn normalize_prolog_error(&self, error: MachineError) -> MachineError {
        if let MachineError::PredicateNotFound(ref name) = error {
            if name.contains('/') {
                match self.flags.get("unknown") {
                    Some(Term::Str(s)) if s.as_ref() == "fail" => {
                        return MachineError::UnificationFailed(String::new())
                    }
                    Some(Term::Str(s)) if s.as_ref() == "warning" => {
                        eprintln!("Warning: undefined procedure {name}");
                        return MachineError::UnificationFailed(String::new());
                    }
                    _ => {}
                }
            }
        }
        error.into_prolog()
    }
}
pub(crate) trait ConfigExt {
    fn config_library(&mut self, name: &str, args: &[Term]) -> Result<()>;
}
impl ConfigExt for Machine {
    fn config_library(&mut self, name: &str, args: &[Term]) -> Result<()> {
        let a: Vec<_> = args.iter().map(|a| self.uf.resolve(a)).collect();
        match name {
            "halt" => {
                let status = match a.first() {
                    None => 0,
                    Some(Term::Const(n)) => *n,
                    Some(Term::Var(_)) => return Err(instantiation()),
                    Some(value) => return Err(type_error("integer", value)),
                };
                self.flush_prolog_streams()?;
                Err(MachineError::Halt(status))
            }

            "char_conversion" | "current_char_conversion" => {
                fn character(t: &Term, allow_var: bool) -> Result<Option<char>> {
                    if matches!(t, Term::Var(_)) {
                        return if allow_var {
                            Ok(None)
                        } else {
                            Err(instantiation())
                        };
                    }
                    if let Term::Str(s) = t {
                        let mut chars = s.chars();
                        if let (Some(c), None) = (chars.next(), chars.next()) {
                            return Ok(Some(c));
                        }
                    }
                    Err(type_error("character", t))
                }
                let query = name == "current_char_conversion";
                let from = character(&a[0], query)?;
                let to = character(&a[1], query)?;
                if !query {
                    let (from, to) = (from.unwrap(), to.unwrap());
                    if from == to {
                        self.host.char_conversion.remove(&from);
                    } else {
                        self.host.char_conversion.insert(from, to);
                    }
                    return Ok(());
                }
                // Materialize a snapshot: later mutations cannot alter redo answers.
                let rows = self
                    .host
                    .char_conversion
                    .iter()
                    .filter(|(f, t)| from.is_none_or(|c| c == **f) && to.is_none_or(|c| c == **t))
                    .map(|(f, t)| {
                        vec![
                            (args[0].clone(), Term::str(f.to_string())),
                            (args[1].clone(), Term::str(t.to_string())),
                        ]
                    })
                    .collect();
                self.alternatives(rows)
            }
            "initialization" => self.invoke_prolog(vec![args[0].clone()]),
            "multifile" | "discontiguous" => self.validate_declaration(&a[0]),
            "current_prolog_flag" => {
                if !matches!(a[0], Term::Var(_) | Term::Str(_)) {
                    return Err(type_error("atom", &a[0]));
                }
                let rows = self
                    .host
                    .flags
                    .iter()
                    .map(|(k, v)| {
                        vec![
                            (args[0].clone(), Term::str(k.as_str())),
                            (args[1].clone(), v.clone()),
                        ]
                    })
                    .collect();
                self.alternatives(rows)
            }
            "set_prolog_flag" => {
                let Term::Str(flag) = &a[0] else {
                    return Err(if matches!(a[0], Term::Var(_)) {
                        instantiation()
                    } else {
                        type_error("atom", &a[0])
                    });
                };
                if matches!(a[1], Term::Var(_)) {
                    return Err(instantiation());
                }
                if !self.host.flags.contains_key(flag.as_ref()) {
                    return Err(domain_error("prolog_flag", &a[0]));
                }
                if !matches!(
                    flag.as_ref(),
                    "unknown" | "double_quotes" | "char_conversion" | "debug"
                ) {
                    return Err(error(Term::compound(
                        "permission_error",
                        vec![Term::str("modify"), Term::str("flag"), a[0].clone()],
                    )));
                }
                let valid = match &a[1] {
                    Term::Str(v) => match flag.as_ref() {
                        "unknown" => matches!(v.as_ref(), "error" | "fail" | "warning"),
                        "double_quotes" => matches!(v.as_ref(), "codes" | "chars" | "atom"),
                        _ => matches!(v.as_ref(), "on" | "off"),
                    },
                    _ => false,
                };
                if !valid {
                    return Err(domain_error(
                        "flag_value",
                        &Term::compound("+", vec![a[0].clone(), a[1].clone()]),
                    ));
                }
                if flag.as_ref() == "debug" {
                    self.host.debug = matches!(&a[1], Term::Str(s) if s.as_ref()=="on");
                }
                self.host.flags.insert(flag.to_string(), a[1].clone());
                Ok(())
            }
            "op" | "current_op" => {
                let p = match &a[0] {
                    Term::Var(_) if name == "current_op" => None,
                    Term::Var(_) => return Err(instantiation()),
                    Term::Const(n) if (0..=1200).contains(n) => Some(*n as u16),
                    Term::Const(_) => return Err(domain_error("operator_priority", &a[0])),
                    _ => return Err(type_error("integer", &a[0])),
                };
                let spec = match &a[1] {
                    Term::Var(_) if name == "current_op" => None,
                    Term::Var(_) => return Err(instantiation()),
                    Term::Str(s)
                        if matches!(
                            s.as_ref(),
                            "fx" | "fy" | "xf" | "yf" | "xfx" | "xfy" | "yfx"
                        ) =>
                    {
                        Some(s.to_string())
                    }
                    Term::Str(_) => return Err(domain_error("operator_specifier", &a[1])),
                    _ => return Err(type_error("atom", &a[1])),
                };
                if name == "current_op" {
                    if !matches!(a[2], Term::Var(_) | Term::Str(_)) {
                        return Err(type_error("atom", &a[2]));
                    }
                    let rows = self
                        .host
                        .operators
                        .0
                        .iter()
                        .flat_map(|(n, ops)| ops.iter().map(move |(p, s)| (n, p, s)))
                        .map(|(n, p, s)| {
                            vec![
                                (args[0].clone(), Term::Const(*p as i64)),
                                (args[1].clone(), Term::str(s.as_str())),
                                (args[2].clone(), Term::str(n.as_str())),
                            ]
                        })
                        .collect();
                    return self.alternatives(rows);
                }
                let names = match &a[2] {
                    Term::Str(s) if s.as_ref() != "[]" => vec![a[2].clone()],
                    Term::Var(_) => return Err(instantiation()),
                    _ => self.prolog_list(&a[2])?,
                };
                for t in &names {
                    let t = self.uf.resolve(t);
                    let Term::Str(n) = &t else {
                        return Err(if matches!(t, Term::Var(_)) {
                            instantiation()
                        } else {
                            type_error("atom", &t)
                        });
                    };
                    if matches!(n.as_ref(), "," | "[]" | "{}")
                        || (n.as_ref() == "|"
                            && (p.unwrap() > 0 && p.unwrap() < 1001
                                || !matches!(spec.as_deref(), Some("xfx" | "xfy" | "yfx"))))
                    {
                        return Err(error(Term::compound(
                            "permission_error",
                            vec![Term::str("modify"), Term::str("operator"), t],
                        )));
                    }
                }
                for t in names {
                    let Term::Str(n) = self.uf.resolve(&t) else {
                        unreachable!()
                    };
                    self.host
                        .operators
                        .set(p.unwrap(), spec.as_ref().unwrap(), &n);
                }
                Ok(())
            }
            _ => unreachable!(),
        }
    }
}

pub(crate) trait ErrorExt {
    fn into_prolog(self) -> Self;
}
impl ErrorExt for MachineError {
    /// Convert the legacy arithmetic API's fixed diagnostics at execution
    /// boundaries. Low-level integer callers retain their existing errors.
    fn into_prolog(self) -> Self {
        let formal = match &self {
            Self::UnboundOperand => Term::str("instantiation_error"),
            Self::OperandType { expected, actual } => Term::compound(
                "type_error",
                vec![Term::str(expected.as_str()), actual.clone()],
            ),
            Self::UnknownOperation { name, arity } => Term::compound(
                "type_error",
                vec![
                    Term::str("evaluable"),
                    Term::compound(
                        "/",
                        vec![Term::str(name.as_str()), Term::Const(*arity as i64)],
                    ),
                ],
            ),
            Self::ArithmeticError(message) => {
                let kind = match message.as_str() {
                    "Division by zero" => "zero_divisor",
                    "Integer overflow (signed 61-bit range)" => "int_overflow",
                    "float_overflow" => "float_overflow",
                    "underflow" => "underflow",
                    "undefined" => "undefined",
                    _ => return self,
                };
                Term::compound("evaluation_error", vec![Term::str(kind)])
            }
            Self::PredicateNotFound(name) => {
                let Some((name, arity)) = name.rsplit_once('/') else {
                    return self;
                };
                let Ok(arity) = arity.parse::<i64>() else {
                    return self;
                };
                Term::compound(
                    "existence_error",
                    vec![
                        Term::str("procedure"),
                        Term::compound("/", vec![Term::str(name), Term::Const(arity)]),
                    ],
                )
            }
            _ => return self,
        };
        Self::Exception(Term::compound("error", vec![formal, Term::str("lam")]))
    }
}
