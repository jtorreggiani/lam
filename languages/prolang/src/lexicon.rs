//! The typed lexicon built during semantic analysis. One spelling
//! belongs to exactly one word class (the no-homograph rule), kinds form
//! a tree rooted at `thing`, and relations carry a typed signature that
//! the resolver checks for facts, rules, and questions.

use crate::ast::Type;
use std::collections::{BTreeMap, HashMap};

pub const ROOT_KIND: &str = "thing";

/// Reserved identifier prefix for generated predicates (answer plumbing).
const RESERVED_PREFIX: &str = "prolang_";

/// Function words of the surface grammar. No declared word may collide
/// with one (compared lowercased, since the parser matches function
/// words case-insensitively).
const RESERVED_WORDS: &[&str] = &[
    "a", "an", "the", "is", "can", "kind", "of", "if", "then", "does", "what",
];

#[derive(Debug)]
pub struct Relation {
    pub from: String,
    pub to: String,
    /// Infinitive form used by `does X <infinitive> Y?` questions.
    pub infinitive: String,
}

#[derive(Debug)]
pub struct NameEntry {
    /// Display form as declared (`Earth`, `Copper`).
    pub surface: String,
    pub kind: String,
    /// Whether the name is spoken with a definite article (`the Earth`).
    pub article: bool,
}

/// Declaration order is preserved (the `order` vectors) so generated
/// code and answers are deterministic.
#[derive(Debug)]
pub struct Lexicon {
    pub(crate) signatures: BTreeMap<String, Vec<Type>>,
    kinds: HashMap<String, String>, // kind -> parent kind
    kind_order: Vec<String>,
    relations: HashMap<String, Relation>, // key: third-person singular
    relation_order: Vec<String>,
    infinitives: HashMap<String, String>, // infinitive -> 3s key
    names: HashMap<String, NameEntry>,    // key: constant (lowercased surface)
    name_order: Vec<String>,
}

impl Default for Lexicon {
    fn default() -> Self {
        Self::new()
    }
}

impl Lexicon {
    pub fn new() -> Self {
        Lexicon {
            signatures: BTreeMap::new(),
            kinds: HashMap::new(),
            kind_order: Vec::new(),
            relations: HashMap::new(),
            relation_order: Vec::new(),
            infinitives: HashMap::new(),
            names: HashMap::new(),
            name_order: Vec::new(),
        }
    }

    /// No spelling may belong to two word classes (P6: one word, one
    /// meaning, one part of speech).
    fn check_fresh(&self, word: &str) -> Result<(), String> {
        if word == ROOT_KIND {
            return Err(format!("'{word}' is the built-in root kind"));
        }
        if word.starts_with(RESERVED_PREFIX) {
            return Err(format!(
                "words starting with '{RESERVED_PREFIX}' are reserved"
            ));
        }
        if RESERVED_WORDS.contains(&word.to_lowercase().as_str()) {
            return Err(format!("'{word}' is a reserved word of the language"));
        }
        let class = if self.kinds.contains_key(word) {
            "a kind"
        } else if self.relations.contains_key(word) {
            "a relation"
        } else if self.infinitives.contains_key(word) {
            "the infinitive of a relation"
        } else if self.names.contains_key(word) {
            "a name"
        } else {
            return Ok(());
        };
        Err(format!("'{word}' is already defined as {class}"))
    }

    pub fn define_kind(&mut self, name: &str, parent: &str) -> Result<(), String> {
        self.check_fresh(name)?;
        if parent != ROOT_KIND && !self.kinds.contains_key(parent) {
            return Err(format!("unknown kind '{parent}'"));
        }
        self.kinds.insert(name.to_string(), parent.to_string());
        self.kind_order.push(name.to_string());
        Ok(())
    }

    pub fn define_relation(&mut self, verb: &str, from: &str, to: &str) -> Result<(), String> {
        self.check_fresh(verb)?;
        let infinitive = verb
            .strip_suffix('s')
            .filter(|stem| !stem.is_empty())
            .ok_or_else(|| {
                format!("a relation is defined by its third-person form ('orbits'), got '{verb}'")
            })?
            .to_string();
        if infinitive != verb {
            self.check_fresh(&infinitive)?;
        }
        for kind in [from, to] {
            if !self.is_kind(kind) {
                return Err(format!("unknown kind '{kind}'"));
            }
        }
        self.infinitives
            .insert(infinitive.clone(), verb.to_string());
        self.relations.insert(
            verb.to_string(),
            Relation {
                from: from.to_string(),
                to: to.to_string(),
                infinitive,
            },
        );
        self.relation_order.push(verb.to_string());
        Ok(())
    }

    pub fn define_name(&mut self, surface: &str, kind: &str, article: bool) -> Result<(), String> {
        let constant = surface.to_lowercase();
        self.check_fresh(&constant)?;
        if !self.is_kind(kind) {
            return Err(format!("unknown kind '{kind}'"));
        }
        self.names.insert(
            constant.clone(),
            NameEntry {
                surface: surface.to_string(),
                kind: kind.to_string(),
                article,
            },
        );
        self.name_order.push(constant);
        Ok(())
    }

    pub fn is_kind(&self, kind: &str) -> bool {
        kind == ROOT_KIND || self.kinds.contains_key(kind)
    }

    /// Walks the parent chain: every kind is a subkind of itself and of
    /// `thing`.
    pub fn is_subkind(&self, child: &str, ancestor: &str) -> bool {
        if ancestor == ROOT_KIND {
            return true;
        }
        let mut current = child;
        loop {
            if current == ancestor {
                return true;
            }
            match self.kinds.get(current) {
                Some(parent) => current = parent,
                None => return false,
            }
        }
    }

    pub fn relation(&self, verb: &str) -> Option<&Relation> {
        self.relations.get(verb)
    }

    /// Resolves an infinitive (`orbit`) to its lexicon key (`orbits`).
    pub fn infinitive(&self, verb: &str) -> Option<&str> {
        self.infinitives.get(verb).map(String::as_str)
    }

    pub fn name(&self, constant: &str) -> Option<&NameEntry> {
        self.names.get(constant)
    }

    /// Declared names in declaration order, as (constant, entry).
    pub fn names_in_order(&self) -> impl Iterator<Item = (&str, &NameEntry)> {
        self.name_order.iter().map(|c| (c.as_str(), &self.names[c]))
    }

    /// Declared kinds in declaration order, as (kind, parent).
    pub fn kinds_in_order(&self) -> impl Iterator<Item = (&str, &str)> {
        self.kind_order
            .iter()
            .map(|k| (k.as_str(), self.kinds[k].as_str()))
    }

    /// Declared relations in declaration order, as (verb3s, relation).
    pub fn relations_in_order(&self) -> impl Iterator<Item = (&str, &Relation)> {
        self.relation_order
            .iter()
            .map(|v| (v.as_str(), &self.relations[v]))
    }
}
