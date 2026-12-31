//! The language-neutral logical core of prolang. Surface languages
//! (`en`, later `es`, ...) parse into these forms and verbalize answers
//! out of them; nothing here contains surface text beyond lexicon keys.
//!
//! v0 models the knowledge tier only: unary kind-membership atoms,
//! binary relation atoms, single-body-atom rules, and three question
//! shapes. Variables are rule-scoped indices typed by kind.

/// A parsed program: runtime items only. `Define` declarations are
/// consumed into the [`crate::lexicon::Lexicon`] during parsing.
#[derive(Debug, Default)]
pub struct Program {
    pub items: Vec<Item>,
}

#[derive(Debug)]
pub enum Item {
    Fact(Atom),
    Rule(Rule),
    Question(Question),
}

/// One logical atom. `Kind` predicates are unary (membership), and
/// `Relation` predicates are binary; argument counts are enforced by
/// construction in the parsers.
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
}

#[derive(Debug, Clone)]
pub enum Arg {
    /// A declared name's constant (lowercased surface form).
    Constant(String),
    /// Rule- or question-scoped variable index into `Rule::vars`.
    Var(usize),
}

/// A conditional rule: `if <body>, then <head>`. `vars[i]` is the kind
/// of variable `i`; the body is a single relation atom in v0.
#[derive(Debug)]
pub struct Rule {
    pub vars: Vec<String>,
    pub body: Atom,
    pub head: Atom,
}

#[derive(Debug)]
pub enum Question {
    /// Ground query: entailed => affirmation, else refusal.
    YesNo(Atom),
    /// Enumeration query with exactly one `Arg::Var(0)` in the atom;
    /// each solution verbalizes as a sentence, none => refusal.
    Which(Atom),
}
