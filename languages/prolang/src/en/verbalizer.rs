//! Renders core-AST answers as controlled English. The refusal wording
//! is the spec's S6 template: non-entailment is answered honestly, never
//! as "No" (which would itself be an unsourced claim).

use crate::ast::{Arg, Atom, Pred};
use crate::lexicon::Lexicon;
use crate::surface::Surface;

pub struct English;

fn article_for(word: &str) -> &'static str {
    match word.chars().next() {
        Some('a' | 'e' | 'i' | 'o' | 'u') => "an",
        _ => "a",
    }
}

/// Mid-sentence form of a name ("the Moon", "Copper").
fn mid_form(lexicon: &Lexicon, constant: &str) -> String {
    let entry = lexicon
        .name(constant)
        .expect("verbalized names are declared");
    if entry.article {
        format!("the {}", entry.surface)
    } else {
        entry.surface.clone()
    }
}

fn constant(arg: &Arg) -> &str {
    match arg {
        Arg::Constant(c) => c,
        _ => panic!("verbalized atom argument must be ground"),
    }
}

impl Surface for English {
    fn affirmation(&self, lexicon: &Lexicon, atom: &Atom) -> String {
        let subject = || self.subject_form(lexicon, constant(&atom.args[0]));
        match &atom.pred {
            Pred::Named(_) => "Yes.".into(),
            Pred::Kind(kind) => format!("Yes. {} is {} {kind}.", subject(), article_for(kind)),
            Pred::Relation(verb) => {
                let object = mid_form(lexicon, constant(&atom.args[1]));
                format!("Yes. {} {verb} {object}.", subject())
            }
        }
    }

    fn comparison_answer(&self, holds: bool) -> String {
        if holds { "Yes." } else { "No." }.into()
    }

    fn refusal(&self) -> String {
        "I do not have that information.".to_string()
    }

    fn subject_form(&self, lexicon: &Lexicon, constant: &str) -> String {
        let entry = lexicon
            .name(constant)
            .expect("verbalized names are declared");
        if entry.article {
            format!("The {}", entry.surface)
        } else {
            entry.surface.clone()
        }
    }

    fn object_form(&self, lexicon: &Lexicon, constant: &str) -> String {
        mid_form(lexicon, constant)
    }

    fn which_frame(&self, lexicon: &Lexicon, atom: &Atom) -> (String, String) {
        match &atom.pred {
            Pred::Named(_) => unreachable!("formal queries project variables"),
            Pred::Kind(kind) => (String::new(), format!(" is {} {kind}.", article_for(kind))),
            Pred::Relation(verb) if matches!(atom.args[0], Arg::Var(_)) => {
                let object = mid_form(lexicon, constant(&atom.args[1]));
                (String::new(), format!(" {verb} {object}."))
            }
            Pred::Relation(verb) => {
                let subject = self.subject_form(lexicon, constant(&atom.args[0]));
                (format!("{subject} {verb} "), ".".to_string())
            }
        }
    }
}
