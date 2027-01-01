//! The seam between the language-neutral core and a surface language.
//! The compiler verbalizes every answer at compile time (affirmations,
//! refusals, enumeration sentences), so execution never consults the
//! surface again: a compiled program speaks the language it was written
//! in.

use crate::ast::Atom;
use crate::lexicon::Lexicon;

pub trait Surface {
    /// "Yes. <the atom as a sentence>." for a ground yes/no question.
    fn affirmation(&self, lexicon: &Lexicon, atom: &Atom) -> String;

    /// The in-language answer when the knowledge base entails neither
    /// the claim nor its negation.
    fn refusal(&self) -> String;

    /// Numeric comparisons have a definite truth value.
    fn comparison_answer(&self, holds: bool) -> String;

    /// Sentence-initial form of a name ("The Moon", "Copper").
    fn subject_form(&self, lexicon: &Lexicon, constant: &str) -> String;

    /// Mid-sentence form of a name ("the Moon", "Copper").
    fn object_form(&self, lexicon: &Lexicon, constant: &str) -> String;

    /// Text before and after the answer variable in a complete sentence.
    fn which_frame(&self, lexicon: &Lexicon, atom: &Atom) -> (String, String);
}
