//! The English surface of prolang. `parse` turns controlled-English
//! source into a Pest tree. Semantic analysis resolves the tree into a
//! language-neutral AST and lexicon. `English` renders the answers.
//! A future `prolang-es` is a sibling module implementing the same two
//! seams against the unchanged core.

mod parser;
mod semantic;
mod verbalizer;

pub use parser::parse;
pub use verbalizer::English;
