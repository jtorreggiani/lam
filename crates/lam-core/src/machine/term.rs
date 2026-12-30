// src/machine/term.rs
//! Definition of terms in the LAM system.
//!
//! Compound terms and string constants are reference-counted (`Rc<str>`,
//! `Rc<[Term]>`), so cloning a term is O(1) at every shared boundary and
//! binding a variable to a large structure shares it instead of copying.
//! Terms are immutable once constructed, which makes the sharing safe.

use std::fmt;
use std::rc::Rc;

/// The various types of terms.
#[derive(Debug, PartialEq, Eq, Clone, Hash)]
pub enum Term {
    /// A constant integer.
    Const(i64),
    /// A finite floating-point number (distinct from an integer).
    Float(super::numeric::Float),
    /// A variable (identified by an ID).
    Var(usize),
    /// A compound term with a functor and a list of arguments.
    Compound(Rc<str>, Rc<[Term]>),
    /// A lambda abstraction (parameter and body).
    Lambda(usize, Box<Term>),
    /// Function application.
    App(Box<Term>, Box<Term>),
    /// A probabilistic term.
    Prob(Box<Term>),
    /// A constraint with a name and arguments. (Reserved; not executed by
    /// the machine. Rc-typed so this variant does not inflate Term's size —
    /// every register write and binding copies a Term, so the largest
    /// variant sets the cost of all of them.)
    Constraint(Rc<str>, Rc<[Term]>),
    /// A modal term. (Reserved.)
    Modal(Rc<str>, Box<Term>),
    /// A temporal term. (Reserved.)
    Temporal(Rc<str>, Box<Term>),
    /// A higher–order term.
    HigherOrder(Box<Term>),
    /// A string constant.
    Str(Rc<str>),
}

impl Term {
    /// Convenience constructor accepting any stringy functor and argument
    /// vector (e.g. `Term::compound("f", vec![a, b])`).
    pub fn compound(functor: impl Into<Rc<str>>, args: impl Into<Rc<[Term]>>) -> Term {
        Term::Compound(functor.into(), args.into())
    }

    /// Convenience constructor for string constants.
    pub fn str(value: impl Into<Rc<str>>) -> Term {
        Term::Str(value.into())
    }
}

impl fmt::Display for Term {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Term::Const(n) => write!(f, "{}", n),
            Term::Float(n) => write!(f, "{}", n),
            Term::Str(s) => write!(f, "{}", s),
            Term::Var(id) => write!(f, "Var({})", id),
            Term::Compound(functor, args) => {
                write!(f, "{}(", functor)?;
                for (i, arg) in args.iter().enumerate() {
                    if i > 0 { write!(f, ", ")?; }
                    write!(f, "{}", arg)?;
                }
                write!(f, ")")
            },
            other => write!(f, "{:?}", other),
        }
    }
}
