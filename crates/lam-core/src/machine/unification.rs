// src/machine/unification.rs
//! Trailed variable binding store (the machine's substitution).
//!
//! Bindings live in a flat `Vec` indexed by variable id (variable ids are
//! allocated densely by the machine), so resolution is array indexing rather
//! than hashing. Every bind is recorded on the trail; backtracking rolls the
//! store back with `undo_trail`. Reads do not touch the trail.

use rustc_hash::FxBuildHasher;
use std::collections::HashMap;

use crate::machine::error_handling::MachineError;
use crate::machine::term::Term;

/// Hash map with a fast non-cryptographic hasher for the sparse tier.
type FxHashMap<K, V> = HashMap<K, V, FxBuildHasher>;

/// Variable ids below this bound live in the dense `Vec`; anything larger
/// (long-running programs allocate fresh ids monotonically, and arbitrary
/// ids can arrive through the public API) falls back to the sparse map.
const DENSE_LIMIT: usize = 1 << 22;

/// Trailed variable binding store.
///
/// (Historically named `UnionFind`; the union-find machinery — ranks, path
/// compression — was removed because compression forced trail writes on
/// reads. What remains is a flat store with chain-chasing resolution, which
/// is also the WAM's model.)
///
/// The trail stores only the bound variable's id (the machine binds fresh,
/// unbound variables, so the previous binding is `None`). The rare case of
/// re-binding an already-bound variable through the public `bind` API is
/// covered by the `overwrites` side log, consulted during undo.
#[derive(Debug, Clone)]
pub struct BindingStore {
    /// Binding per variable id; `None` (or out of range) means unbound.
    pub bindings: Vec<Option<Term>>,
    /// Bindings for out-of-range variable ids (see `DENSE_LIMIT`).
    pub sparse_bindings: FxHashMap<usize, Term>,
    /// Trail of bound variable ids, rewound by `undo_trail`.
    pub trail: Vec<usize>,
    /// Old values for trail positions that overwrote an existing binding
    /// (public-API rebinding only; the machine never does this).
    pub overwrites: Vec<(usize, Term)>,
}

/// Backwards-compatible alias for [`BindingStore`].
pub type UnionFind = BindingStore;

impl BindingStore {
    /// Creates a new binding store.
    pub fn new() -> Self {
        Self {
            bindings: Vec::new(),
            sparse_bindings: FxHashMap::default(),
            trail: Vec::new(),
            overwrites: Vec::new(),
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
            }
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
        self.install(var, resolved_term);
        Ok(())
    }

    fn install(&mut self, var: usize, resolved_term: Term) {
        // Avoid binding a variable to itself.
        if let Term::Var(v) = &resolved_term {
            if *v == var {
                return;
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
        if let Some(old) = old_binding {
            self.overwrites.push((self.trail.len(), old));
        }
        self.trail.push(var);
    }

    /// Rolls back the trail so that its length becomes `target_len`.
    pub fn undo_trail(&mut self, target_len: usize) {
        while self.trail.len() > target_len {
            let pos = self.trail.len() - 1;
            let var = self.trail.pop().unwrap();
            // Rare path: this position overwrote an existing binding.
            let old = match self.overwrites.last() {
                Some((p, _)) if *p == pos => Some(self.overwrites.pop().unwrap().1),
                _ => None,
            };
            if var < DENSE_LIMIT {
                if var < self.bindings.len() {
                    self.bindings[var] = old;
                }
            } else {
                match old {
                    Some(o) => {
                        self.sparse_bindings.insert(var, o);
                    }
                    None => {
                        self.sparse_bindings.remove(&var);
                    }
                }
            }
        }
    }
}

/// Representation-specific access to terms. Decomposition returns the next
/// pair and saves siblings in the VM's scratch space. No choice point or GC
/// can interrupt unification, so handles stay valid until the worklist empties.
pub(super) trait Terms {
    type Value;
    fn resolve_value(&self, value: Self::Value) -> Self::Value;
    fn identical(a: &Self::Value, b: &Self::Value) -> bool;
    fn variable(value: &Self::Value) -> Option<usize>;
    fn bind_value(&mut self, id: usize, value: Self::Value);
    fn bind_right(_a: usize, _b: usize) -> bool {
        false
    }
    fn split(&mut self, a: Self::Value, b: Self::Value) -> Option<(Self::Value, Self::Value)>;
    fn work(&mut self) -> &mut Vec<(Self::Value, Self::Value)>;
}

/// The caller owns rollback. On mismatch only discard the pending work,
/// leaving bindings on the trail until the enclosing goal rewinds.
#[inline]
pub(super) fn unify<S: Terms>(store: &mut S, mut a: S::Value, mut b: S::Value) -> bool {
    debug_assert!(store.work().is_empty());
    loop {
        let left = store.resolve_value(a);
        let right = store.resolve_value(b);
        if !S::identical(&left, &right) {
            match (S::variable(&left), S::variable(&right)) {
                (Some(x), Some(y)) if S::bind_right(x, y) => store.bind_value(y, left),
                (Some(x), _) => store.bind_value(x, right),
                (_, Some(y)) => store.bind_value(y, left),
                _ => {
                    if let Some(pair) = store.split(left, right) {
                        (a, b) = pair;
                        continue;
                    }
                    store.work().clear();
                    return false;
                }
            }
        }
        let Some(pair) = store.work().pop() else {
            return true;
        };
        (a, b) = pair;
    }
}

impl<H: super::host::Host> Terms for super::core::Vm<H> {
    type Value = Term;
    fn resolve_value(&self, term: Term) -> Term {
        if matches!(term, Term::Var(_)) {
            self.uf.resolve(&term)
        } else {
            term
        }
    }
    fn identical(a: &Term, b: &Term) -> bool {
        match (a, b) {
            (Term::Var(a), Term::Var(b)) => a == b,
            (Term::Const(a), Term::Const(b)) => a == b,
            (Term::Float(a), Term::Float(b)) => a == b,
            (Term::Str(a), Term::Str(b)) => a == b,
            (Term::Compound(f, x), Term::Compound(g, y)) => {
                (std::rc::Rc::ptr_eq(x, y) || (x.is_empty() && y.is_empty())) && f == g
            }
            _ => false,
        }
    }
    fn variable(term: &Term) -> Option<usize> {
        if let Term::Var(id) = term {
            Some(*id)
        } else {
            None
        }
    }
    fn bind_value(&mut self, id: usize, value: Term) {
        self.uf.install(id, value);
    }
    fn split(&mut self, a: Term, b: Term) -> Option<(Term, Term)> {
        let (Term::Compound(f, x), Term::Compound(g, y)) = (a, b) else {
            return None;
        };
        if x.len() != y.len() || !(std::rc::Rc::ptr_eq(&f, &g) || f == g) {
            return None;
        }
        // Preserve the register API's left-to-right binding order.
        let mut pairs = x.iter().cloned().zip(y.iter().cloned());
        let first = pairs.next()?;
        self.unify_stack.extend(pairs.rev());
        Some(first)
    }
    fn work(&mut self) -> &mut Vec<(Term, Term)> {
        &mut self.unify_stack
    }
}
