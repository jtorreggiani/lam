// src/machine/unification.rs
//! Union–find based variable binding store with trailing for backtracking.
//!
//! Bindings live in a flat `Vec` indexed by variable id (variable ids are
//! allocated densely by the machine), so resolution is array indexing rather
//! than hashing. Every bind is recorded on the trail; backtracking rolls the
//! store back with `undo_trail`. Reads do not touch the trail.

use std::collections::HashMap;

use crate::machine::term::Term;
use crate::machine::error_handling::MachineError;

/// Variable ids below this bound live in the dense `Vec`; anything larger
/// (only reachable by binding arbitrary ids through the public API — the
/// machine allocates ids densely from 0) falls back to the sparse map.
const DENSE_LIMIT: usize = 1 << 20;

/// Represents a trail entry recording a variable's old binding.
#[derive(Debug, Clone)]
pub struct TrailEntry {
    pub var: usize,
    pub old_binding: Option<Term>,
}

/// Variable binding store with a trailing mechanism.
#[derive(Debug, Clone)]
pub struct UnionFind {
    /// Binding per variable id; `None` (or out of range) means unbound.
    pub bindings: Vec<Option<Term>>,
    /// Bindings for out-of-range variable ids (see `DENSE_LIMIT`).
    pub sparse_bindings: HashMap<usize, Term>,
    pub trail: Vec<TrailEntry>,
}

impl UnionFind {
    /// Creates a new UnionFind structure.
    pub fn new() -> Self {
        Self {
            bindings: Vec::new(),
            sparse_bindings: HashMap::new(),
            trail: Vec::new(),
        }
    }

    /// Returns the binding of variable `v`, if any.
    #[inline]
    pub fn binding(&self, v: usize) -> Option<&Term> {
        if v < DENSE_LIMIT {
            self.bindings.get(v).and_then(|b| b.as_ref())
        } else {
            self.sparse_bindings.get(&v)
        }
    }

    /// Returns true if no variable is currently bound.
    pub fn is_unbound_everywhere(&self) -> bool {
        self.bindings.iter().all(|b| b.is_none()) && self.sparse_bindings.is_empty()
    }

    /// Resolves a term to its current top-level binding: chases variable
    /// chains until an unbound variable or a non-variable term is reached.
    /// Non-variable terms resolve to themselves (cloned).
    pub fn resolve(&self, term: &Term) -> Term {
        self.resolve_ref(term).clone()
    }

    /// Reference version of `resolve`: chases variable chains without
    /// cloning. The returned reference is either `term` itself or a binding
    /// stored in this structure.
    #[inline]
    pub fn resolve_ref<'a>(&'a self, term: &'a Term) -> &'a Term {
        let mut current = term;
        while let Term::Var(v) = current {
            match self.binding(*v) {
                Some(bound) => current = bound,
                None => break,
            }
        }
        current
    }

    /// Resolves a term fully, including variables nested inside compound
    /// terms. Used for output and arithmetic evaluation.
    pub fn resolve_deep(&self, term: &Term) -> Term {
        let t = self.resolve_ref(term);
        match t {
            Term::Compound(f, args) => {
                let resolved_args = args.iter().map(|a| self.resolve_deep(a)).collect();
                Term::Compound(f.clone(), resolved_args)
            },
            other => other.clone(),
        }
    }

    /// Binds the variable `var` to `term` (after resolution), recording the
    /// previous binding on the trail.
    pub fn bind(&mut self, var: usize, term: &Term) -> Result<(), MachineError> {
        let resolved_term = self.resolve(term);
        self.bind_owned(var, resolved_term)
    }

    /// Binds `var` to an already-resolved term the caller owns (no clone).
    pub fn bind_owned(&mut self, var: usize, resolved_term: Term) -> Result<(), MachineError> {
        // Avoid binding a variable to itself.
        if let Term::Var(v) = &resolved_term {
            if *v == var {
                return Ok(());
            }
        }
        let old_binding = if var < DENSE_LIMIT {
            if self.bindings.len() <= var {
                self.bindings.resize(var + 1, None);
            }
            std::mem::replace(&mut self.bindings[var], Some(resolved_term))
        } else {
            self.sparse_bindings.insert(var, resolved_term)
        };
        self.trail.push(TrailEntry { var, old_binding });
        Ok(())
    }

    /// Rolls back the trail so that its length becomes `target_len`.
    pub fn undo_trail(&mut self, target_len: usize) {
        while self.trail.len() > target_len {
            if let Some(entry) = self.trail.pop() {
                if entry.var < DENSE_LIMIT {
                    if entry.var < self.bindings.len() {
                        self.bindings[entry.var] = entry.old_binding;
                    }
                } else {
                    match entry.old_binding {
                        Some(old) => { self.sparse_bindings.insert(entry.var, old); },
                        None => { self.sparse_bindings.remove(&entry.var); },
                    }
                }
            }
        }
    }
}
