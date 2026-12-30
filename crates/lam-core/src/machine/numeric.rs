//! Typed numeric values shared by language frontends. Integer-only register
//! arithmetic remains in `arithmetic`; term arithmetic distinguishes integers
//! from finite IEEE-754 binary64 values and explicit integer/float division.
use super::{
    arithmetic::{binary, checked_integer, MAX_INTEGER, MIN_INTEGER},
    error_handling::MachineError,
    term::Term,
};
use std::{cmp::Ordering, fmt};

/// Finite floating-point term. The bit representation gives terms a stable
/// Eq/Hash implementation; zero is canonicalized so equal zeros hash equally.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub struct Float(u64);
impl Float {
    pub fn new(value: f64) -> Result<Self, MachineError> {
        if value.is_nan() {
            return Err(error("undefined"));
        }
        if !value.is_finite() {
            return Err(error("float_overflow"));
        }
        Ok(Self(if value == 0.0 {
            0.0f64.to_bits()
        } else {
            value.to_bits()
        }))
    }
    pub fn parse_literal(text: &str) -> Result<Self, MachineError> {
        let value = text
            .parse::<f64>()
            .map_err(|_| error("Invalid float literal"))?;
        let significand = text.split(['e', 'E']).next().unwrap_or(text);
        if value == 0.0 && significand.chars().any(|c| matches!(c, '1'..='9')) {
            return Err(error("underflow"));
        }
        Self::new(value)
    }
    pub fn value(self) -> f64 {
        f64::from_bits(self.0)
    }
}
impl fmt::Display for Float {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        let mut text = format!("{:?}", self.value());
        if let Some(exponent) = text.find('e') {
            if !text[..exponent].contains('.') {
                text.insert_str(exponent, ".0");
            }
        }
        f.write_str(&text)
    }
}
fn error(kind: &str) -> MachineError {
    MachineError::ArithmeticError(kind.into())
}

#[derive(Debug, Clone, Copy)]
pub enum Number {
    Integer(i64),
    Float(Float),
}
impl Number {
    pub fn term(self) -> Term {
        match self {
            Self::Integer(n) => Term::Const(n),
            Self::Float(f) => Term::Float(f),
        }
    }
    pub fn as_float(self) -> f64 {
        match self {
            Self::Integer(n) => n as f64,
            Self::Float(f) => f.value(),
        }
    }
    pub fn integer(self) -> Result<i64, MachineError> {
        match self {
            Self::Integer(n) => checked_integer(n),
            _ => Err(MachineError::type_error("integer", self.term())),
        }
    }
    pub fn float(value: f64) -> Result<Self, MachineError> {
        Float::new(value).map(Self::Float)
    }
}
// Do not convert a large integer to f64 before comparison: that loses bits.
// For finite floats within the integer domain, truncation and the fractional
// part together give an exact mixed comparison.
fn compare_int_float(n: i64, f: f64) -> Ordering {
    if f >= (1u64 << 63) as f64 {
        return Ordering::Less;
    }
    if f < i64::MIN as f64 {
        return Ordering::Greater;
    }
    let whole = f.trunc() as i64;
    match n.cmp(&whole) {
        Ordering::Equal if f.fract() > 0.0 => Ordering::Less,
        Ordering::Equal if f.fract() < 0.0 => Ordering::Greater,
        order => order,
    }
}
impl PartialOrd for Number {
    fn partial_cmp(&self, other: &Self) -> Option<Ordering> {
        Some(match (*self, *other) {
            (Self::Integer(a), Self::Integer(b)) => a.cmp(&b),
            (Self::Float(a), Self::Float(b)) => a.value().partial_cmp(&b.value()).unwrap(),
            (Self::Integer(a), Self::Float(b)) => compare_int_float(a, b.value()),
            (Self::Float(a), Self::Integer(b)) => compare_int_float(b, a.value()).reverse(),
        })
    }
}
impl PartialEq for Number {
    fn eq(&self, other: &Self) -> bool {
        self.partial_cmp(other) == Some(Ordering::Equal)
    }
}
/// Numeric equality (unlike term unification) allows mixed integer/float types.
pub fn compare(op: super::instruction::CmpOp, a: Number, b: Number) -> bool {
    use super::instruction::CmpOp;
    let order = a.partial_cmp(&b).unwrap();
    match op {
        CmpOp::Lt => order.is_lt(),
        CmpOp::Gt => order.is_gt(),
        CmpOp::Le => !order.is_gt(),
        CmpOp::Ge => !order.is_lt(),
        CmpOp::Eq => order.is_eq(),
        CmpOp::Ne => !order.is_eq(),
    }
}
pub fn apply_binary(op: &str, a: Number, b: Number) -> Result<Number, MachineError> {
    use Number::Integer as I;
    if let I(n) = b {
        checked_integer(n)?;
    }
    if let I(n) = a {
        checked_integer(n)?;
    }
    match op {
        "+" | "-" | "*" => {
            if let (I(x), I(y)) = (a, b) {
                return binary(op, x, y).map(I);
            }
            let (x, y) = (a.as_float(), b.as_float());
            let result = match op {
                "+" => x + y,
                "-" => x - y,
                _ => x * y,
            };
            if op == "*" && result == 0.0 && x != 0.0 && y != 0.0 {
                return Err(error("underflow"));
            }
            Number::float(result)
        }
        "/" => {
            if b.as_float() == 0.0 {
                return Err(error("Division by zero"));
            }
            let result = a.as_float() / b.as_float();
            if result == 0.0 && a.as_float() != 0.0 {
                return Err(error("underflow"));
            }
            Number::float(result)
        }
        "//" | "div" | "mod" | "rem" => {
            let (x, y) = (a.integer()?, b.integer()?);
            if y == 0 {
                return Err(error("Division by zero"));
            }
            let (x, y) = (x as i128, y as i128);
            let q = x / y;
            let r = x % y;
            let result = match op {
                "//" => q,
                "div" => {
                    if r != 0 && (x < 0) != (y < 0) {
                        q - 1
                    } else {
                        q
                    }
                }
                "mod" => {
                    if r != 0 && (r < 0) != (y < 0) {
                        r + y
                    } else {
                        r
                    }
                }
                _ => r,
            };
            checked_integer(result as i64).map(I)
        }
        "/\\" | "\\/" | "xor" | "<<" | ">>" => {
            let (x, y) = (a.integer()?, b.integer()?);
            let value = match op {
                "/\\" => x & y,
                "\\/" => x | y,
                "xor" => x ^ y,
                "<<" | ">>" => {
                    let left = (op == "<<") == (y >= 0);
                    let shift = y.unsigned_abs();
                    if left {
                        if x == 0 {
                            0
                        } else if shift >= 61 {
                            return Err(error("Integer overflow (signed 61-bit range)"));
                        } else {
                            let n = (x as i128) << shift;
                            if n < MIN_INTEGER as i128 || n > MAX_INTEGER as i128 {
                                return Err(error("Integer overflow (signed 61-bit range)"));
                            }
                            n as i64
                        }
                    } else if shift >= 61 {
                        if x < 0 {
                            -1
                        } else {
                            0
                        }
                    } else {
                        x >> shift
                    }
                }
                _ => unreachable!(),
            };
            checked_integer(value).map(I)
        }
        "**" | "^" => {
            if op == "^" {
                if let (I(x), I(y)) = (a, b) {
                    if y < 0 {
                        return match x {
                            0 => Err(error("undefined")),
                            1 => Ok(I(1)),
                            -1 => Ok(I(if y % 2 == 0 { 1 } else { -1 })),
                            _ => Err(MachineError::type_error("float", a.term())),
                        };
                    }
                    if y >= 0 {
                        let mut exponent = y as u64;
                        let mut base = x;
                        let mut result = 1;
                        while exponent > 0 {
                            if exponent & 1 != 0 {
                                result = binary("*", result, base)?;
                            }
                            exponent >>= 1;
                            if exponent > 0 {
                                base = binary("*", base, base)?;
                            }
                        }
                        return Ok(I(result));
                    }
                }
            }
            if a.as_float() == 0.0 && b.as_float() < 0.0 {
                return Err(error("undefined"));
            }
            let base = a.as_float();
            // Converting a large integer exponent to binary64 loses parity.
            // Compute the magnitude in floating point, but retain its exact sign.
            let result = if let I(exponent) = b {
                if base < 0.0 {
                    let magnitude = (-base).powf(exponent as f64);
                    if exponent % 2 != 0 {
                        -magnitude
                    } else {
                        magnitude
                    }
                } else {
                    base.powf(exponent as f64)
                }
            } else {
                base.powf(b.as_float())
            };
            if result == 0.0 && base != 0.0 {
                return Err(error("underflow"));
            }
            Number::float(result)
        }
        "atan2" => {
            if a.as_float() == 0.0 && b.as_float() == 0.0 {
                return Err(error("undefined"));
            }
            Number::float(a.as_float().atan2(b.as_float()))
        }
        "min" | "max" => {
            let order = a.partial_cmp(&b).unwrap();
            Ok(
                if (op == "min" && !order.is_gt()) || (op == "max" && !order.is_lt()) {
                    a
                } else {
                    b
                },
            )
        }
        _ => Err(error(&format!("Unknown arithmetic functor: {op}"))),
    }
}
pub fn apply_unary(op: &str, a: Number) -> Result<Number, MachineError> {
    use Number::Integer as I;
    if let I(n) = a {
        checked_integer(n)?;
    }
    match op {
        "+" => Ok(a),
        "-" => match a {
            I(n) => binary("-", 0, n).map(I),
            _ => Number::float(-a.as_float()),
        },
        "abs" => match a {
            I(n) => checked_integer(n.abs()).map(I),
            _ => Number::float(a.as_float().abs()),
        },
        "sign" => match a {
            I(n) => Ok(I(n.signum())),
            _ => Number::float(if a.as_float() == 0.0 {
                0.0
            } else {
                a.as_float().signum()
            }),
        },
        "\\" => checked_integer(!a.integer()?).map(I),
        "sqrt" | "sin" | "cos" | "tan" | "asin" | "acos" | "atan" | "exp" | "log" => {
            let x = a.as_float();
            if (op == "sqrt" && x < 0.0) || (op == "log" && x <= 0.0) {
                return Err(error("undefined"));
            }
            let value = match op {
                "sqrt" => x.sqrt(),
                "sin" => x.sin(),
                "cos" => x.cos(),
                "tan" => x.tan(),
                "asin" => x.asin(),
                "acos" => x.acos(),
                "atan" => x.atan(),
                "exp" => x.exp(),
                _ => x.ln(),
            };
            if op == "exp" && value == 0.0 {
                return Err(error("underflow"));
            }
            Number::float(value)
        }
        "float" => Number::float(a.as_float()),
        "floor" | "ceiling" | "truncate" | "round" => {
            if matches!(a, I(_)) {
                return Err(MachineError::type_error("float", a.term()));
            }
            let n = match op {
                "floor" => a.as_float().floor(),
                "ceiling" => a.as_float().ceil(),
                "truncate" => a.as_float().trunc(),
                _ => a.as_float().round(),
            };
            if n < MIN_INTEGER as f64 || n >= (MAX_INTEGER as i128 + 1) as f64 {
                return Err(error("Integer overflow (signed 61-bit range)"));
            }
            Ok(I(n as i64))
        }
        "float_integer_part" | "float_fractional_part" => {
            if matches!(a, I(_)) {
                return Err(MachineError::type_error("float", a.term()));
            }
            Number::float(if op == "float_integer_part" {
                a.as_float().trunc()
            } else {
                a.as_float().fract()
            })
        }
        _ => Err(error(&format!("Unknown arithmetic functor: {op}"))),
    }
}

pub(crate) fn binary_supported(op: &str) -> bool {
    matches!(
        op,
        "+" | "-"
            | "*"
            | "/"
            | "//"
            | "div"
            | "mod"
            | "rem"
            | "min"
            | "max"
            | "**"
            | "^"
            | "atan2"
            | "/\\"
            | "\\/"
            | "xor"
            | "<<"
            | ">>"
    )
}
pub(crate) fn unary_supported(op: &str) -> bool {
    matches!(
        op,
        "+" | "-"
            | "abs"
            | "sign"
            | "float"
            | "floor"
            | "ceiling"
            | "truncate"
            | "round"
            | "float_integer_part"
            | "float_fractional_part"
            | "sqrt"
            | "sin"
            | "cos"
            | "tan"
            | "asin"
            | "acos"
            | "atan"
            | "exp"
            | "log"
            | "\\"
    )
}
