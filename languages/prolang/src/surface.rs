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

    /// Sentence-initial form of a name ("The Moon", "Copper").
    fn subject_form(&self, lexicon: &Lexicon, constant: &str) -> String;

    /// For a which-question: the sentence after the subject
    /// (" orbits the Earth."), completed at runtime per solution.
    fn which_suffix(&self, lexicon: &Lexicon, atom: &Atom) -> String;
}
