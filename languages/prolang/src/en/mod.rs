//! The English surface of prolang. `parse` turns controlled-English
//! source into the language-neutral core AST plus the lexicon its
//! declarations build; `Verbalizer` renders answers back into English.
//! A future `prolang-es` is a sibling module implementing the same two
//! seams against the unchanged core.

mod parser;
mod verbalizer;

pub use parser::parse;
pub use verbalizer::English;
