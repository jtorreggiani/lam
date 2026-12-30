use super::{filter, revise, watches, Arc};
use lam_core::machine::{term::Term, unification::BindingStore};

/// A branch owns only its removal and binding trail entries. Singleton
/// domains are visible as LAM bindings using the domain's zero-based index.
pub struct FiniteDomains {
    domains: Vec<Vec<i64>>,
    constraints: Vec<Arc<i64>>,
    watches: Vec<Vec<usize>>,
    bindings: BindingStore,
    removed: Vec<(usize, usize, i64)>,
    branches: Vec<(usize, usize)>,
}

impl FiniteDomains {
    pub fn new(
        mut domains: Vec<Vec<i64>>,
        constraints: Vec<Arc<i64>>,
    ) -> Result<Option<Self>, &'static str> {
        for domain in &mut domains {
            let mut seen = std::collections::HashSet::new();
            domain.retain(|x| seen.insert(*x));
        }
        let watches = watches(domains.len(), &constraints)?;
        if domains.iter().any(Vec::is_empty)
            || !revise(
                &mut domains,
                &constraints,
                &watches,
                0..constraints.len(),
                |_, _, _| {},
            )
        {
            return Ok(None);
        }
        let mut solver = Self {
            watches,
            domains,
            constraints,
            bindings: BindingStore::new(),
            removed: vec![],
            branches: vec![],
        };
        for i in 0..solver.domains.len() {
            solver.publish(i);
        }
        Ok(Some(solver))
    }

    pub fn domains(&self) -> &[Vec<i64>] {
        &self.domains
    }
    pub fn bindings(&self) -> &BindingStore {
        &self.bindings
    }

    fn publish(&mut self, var: usize) {
        if let [value] = self.domains[var].as_slice() {
            if self.bindings.binding(var).is_none() {
                self.bindings
                    .bind_owned(var, Term::Const(*value))
                    .expect("ground integer");
            }
        }
    }

    /// Push one assignment. Failure leaves both trails unchanged.
    pub fn assign(&mut self, var: usize, value: i64) -> Result<bool, &'static str> {
        let domain = self.domains.get_mut(var).ok_or("unknown domain")?;
        if !domain.contains(&value) {
            return Ok(false);
        }
        let start = self.removed.len();
        self.branches.push((start, self.bindings.trail.len()));
        let mut record = |i, pos, v: &i64| self.removed.push((i, pos, *v));
        filter(domain, var, |v| *v == value, &mut record);
        if !revise(
            &mut self.domains,
            &self.constraints,
            &self.watches,
            self.watches[var].iter().copied(),
            record,
        ) {
            self.undo();
            return Ok(false);
        }
        for i in start..self.removed.len() {
            self.publish(self.removed[i].0);
        }
        Ok(true)
    }

    pub fn undo(&mut self) -> bool {
        let Some((removed, bindings)) = self.branches.pop() else {
            return false;
        };
        for (var, position, value) in self.removed.drain(removed..).rev() {
            self.domains[var].insert(position, value);
        }
        self.bindings.undo_trail(bindings);
        true
    }
}
