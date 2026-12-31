//! Prolang: a controlled-English knowledge programming language on the
//! LAM. Programs are English sentences — declarations build a typed
//! lexicon, facts and rules build a knowledge base, questions compile to
//! queries — and answers come back as English sentences. A question the
//! knowledge base cannot entail is answered "I do not have that
//! information." rather than "No": non-entailment is not falsity.
//!
//! The crate is split along the multilingual seam: `ast` and `lexicon`
//! are language-neutral, `surface::Surface` is the verbalization
//! contract, and `en` is the English implementation of both directions
//! (future surfaces: `es`, ...). Lowering targets the Prolog AST and the
//! shared `lam-ir`/`lam-compiler` path, so a compiled `.pln` is a
//! self-contained `.lam` image that runs on a fresh machine.

pub mod ast;
mod compiler;
pub mod en;
pub mod lexicon;
pub mod surface;

use lam_core::machine::instruction::Instruction;
use std::collections::HashMap;
use std::error::Error;
use std::path::Path;

pub type Program = lam_core::machine::Program<lam_prolog::Prolog>;

/// Compiles prolang source into LAM instructions plus the predicate
/// table, mirroring `compile_prolog`.
pub fn compile_prolang(
    source: &str,
) -> Result<(Vec<Instruction>, HashMap<String, Vec<usize>>), Box<dyn Error>> {
    let (program, lexicon) = en::parse(source)?;
    lam_prolog::compiler::compile_ast(compiler::lower(&program, &lexicon, &en::English))
}

pub fn compile_prolang_file(
    path: &Path,
) -> Result<(Vec<Instruction>, HashMap<String, Vec<usize>>), Box<dyn Error>> {
    compile_prolang(&std::fs::read_to_string(path)?)
}

/// Compile for immediate execution without a serialized image.
pub fn load_prolang_file(path: &Path) -> Result<Program, Box<dyn Error>> {
    let source = std::fs::read_to_string(path)?;
    let (program, lexicon) = en::parse(&source)?;
    lam_prolog::compiler::load_ast(compiler::lower(&program, &lexicon, &en::English))
}

#[cfg(test)]
mod tests {
    use super::*;

    const SOLAR: &str = r#"
A body is a kind of thing.
A planet is a kind of body.
A star is a kind of body.
A satellite is a kind of body.
A body can orbit a body.

The Earth is a planet.
The Moon is a body.
The Sun is a star.

The Earth orbits the Sun.
The Moon orbits the Earth.
If a body orbits a planet, then the body is a satellite.

Does the Earth orbit the Sun?
What orbits the Earth?
Is the Moon a satellite?
Is the Sun a satellite?
"#;

    #[test]
    fn solar_compiles() {
        let (instructions, table) = compile_prolang(SOLAR).expect("compiles");
        assert!(!instructions.is_empty());
        assert!(table.contains_key("orbits/2"), "{:?}", table.keys());
        assert!(table.contains_key("main/0"));
        assert!(table.contains_key("prolang_answer_4/0"));
    }

    #[test]
    fn unknown_kind_is_rejected() {
        let err = en::parse("A pump is a kind of machine.").unwrap_err();
        assert!(err.contains("unknown kind 'machine'"), "{err}");
    }

    #[test]
    fn homographs_are_rejected() {
        let err = en::parse("A star is a kind of thing.\nStar is a star.").unwrap_err();
        assert!(err.contains("already defined"), "{err}");
    }

    #[test]
    fn facts_are_type_checked() {
        let err = en::parse(
            "A body is a kind of thing.\n\
             An idea is a kind of thing.\n\
             A body can orbit a body.\n\
             The Earth is a body.\n\
             Truth is an idea.\n\
             The Earth orbits Truth.",
        )
        .unwrap_err();
        assert!(err.contains("type error"), "{err}");
    }

    #[test]
    fn names_are_declared_once() {
        let err = en::parse(
            "A body is a kind of thing.\n\
             A satellite is a kind of body.\n\
             The Moon is a body.\n\
             The Moon is a satellite.",
        )
        .unwrap_err();
        assert!(err.contains("already defined as a name"), "{err}");
    }

    #[test]
    fn ambiguous_rule_reference_is_rejected() {
        let err = en::parse(
            "A body is a kind of thing.\n\
             A body can orbit a body.\n\
             If a body orbits a body, then the body is a body.",
        )
        .unwrap_err();
        assert!(err.contains("ambiguous reference"), "{err}");
    }

    #[test]
    fn questions_use_the_infinitive() {
        let err = en::parse(
            "A body is a kind of thing.\n\
             A body can orbit a body.\n\
             The Earth is a body.\n\
             The Sun is a body.\n\
             Does the Earth orbits the Sun?",
        )
        .unwrap_err();
        assert!(err.contains("infinitive"), "{err}");
    }
}
