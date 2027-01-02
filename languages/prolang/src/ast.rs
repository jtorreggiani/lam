//! The language-neutral logical core of prolang. Surface languages
//! (`en`, later `es`, ...) parse into these forms and verbalize answers
//! out of them; nothing here contains surface text beyond lexicon keys.
//!
//! Variables are indexed within each clause or query.

/// A parsed program: runtime items only. Declaration sentences are
/// consumed into the [`crate::lexicon::Lexicon`] during parsing.
#[derive(Debug, Default)]
pub struct Program {
    pub items: Vec<Item>,
}

#[derive(Debug)]
pub enum Item {
    Formula {
        name: String,
        arity: usize,
        value: Expr,
    },
    Fact(Atom),
    Rule(Rule),
    Question(Question),
}

/// A call validated against its declared signature.
#[derive(Debug, Clone)]
pub struct Atom {
    pub pred: Pred,
    pub args: Vec<Arg>,
}

#[derive(Debug, Clone)]
pub enum Pred {
    /// Unary membership predicate, keyed by kind name.
    Kind(String),
    /// Binary relation, keyed by its third-person-singular lexicon key.
    Relation(String),
    /// A declared n-ary predicate or property.
    Named(String),
}

#[derive(Debug, Clone)]
pub enum Term {
    /// A declared name's constant (lowercased surface form).
    Constant(String),
    Integer(i64),
    Float(lam_core::machine::numeric::Float),
    Text(String),
    Symbol(String),
    Compound(String, Vec<Term>),
    /// Rule- or question-scoped variable.
    Var(usize),
}

pub type Arg = Term;

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Type {
    Entity(String),
    Number,
    Text,
    Symbol,
    Compound,
    Any,
}

#[derive(Debug)]
pub enum Goal {
    Call(Atom),
    RequireNumber(usize),
    Compute(usize, Expr),
    Compare(Expr, String, Expr),
}

#[derive(Debug)]
pub struct Rule {
    pub body: Vec<Goal>,
    pub head: Atom,
}

#[derive(Debug)]
pub enum Question {
    Find {
        goals: Vec<Goal>,
        columns: Vec<(String, usize)>,
    },
    Calculate(Expr),
    Compare {
        left: Expr,
        op: String,
        right: Expr,
    },
    /// Ground query: entailed => affirmation, else refusal.
    YesNo(Atom),
    /// Enumeration query with exactly one `Arg::Var(0)` in the atom;
    /// each solution verbalizes as a sentence, none => refusal.
    Which(Atom),
}

/// Formula parameters are positional. Calls target previously defined
/// formulas, while operations use the machine's numeric vocabulary.
#[derive(Debug)]
pub enum Expr {
    Integer(i64),
    Float(lam_core::machine::numeric::Float),
    Parameter(usize),
    Variable(usize),
    Operation(String, Vec<Expr>),
    Call(String, Vec<Expr>),
}
