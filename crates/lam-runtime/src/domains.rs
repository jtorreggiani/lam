use lam_core::machine::{term::Term, unification::BindingStore};
use std::collections::VecDeque;

pub struct Arc<T> {
    pub left: usize,
    pub right: usize,
    pub accepts: fn(&T, &T) -> bool,
}

/// Enforce arc consistency once. Use FiniteDomains for reversible search.
pub fn propagate<T>(domains: &mut [Vec<T>], constraints: &[Arc<T>]) -> Result<bool, &'static str> {
    let watches = watches(domains.len(), constraints)?;
    if domains.iter().any(Vec::is_empty) {
        return Ok(false);
    }
    Ok(revise(
        domains,
        constraints,
        &watches,
        0..constraints.len(),
        |_, _, _| {},
    ))
}

fn watches<T>(count: usize, constraints: &[Arc<T>]) -> Result<Vec<Vec<usize>>, &'static str> {
    let mut watches = vec![Vec::new(); count];
    for (i, c) in constraints.iter().enumerate() {
        if c.left == c.right || c.left >= count || c.right >= count {
            return Err("constraints need distinct valid domain indices");
        }
        watches[c.left].push(i);
        watches[c.right].push(i);
    }
    Ok(watches)
}

fn filter<T>(
    values: &mut Vec<T>,
    var: usize,
    mut keep: impl FnMut(&T) -> bool,
    removed: &mut impl FnMut(usize, usize, &T),
) {
    let mut pos = 0;
    values.retain(|v| {
        if keep(v) {
            pos += 1;
            true
        } else {
            removed(var, pos, v);
            false
        }
    });
}

fn revise<T>(
    domains: &mut [Vec<T>],
    constraints: &[Arc<T>],
    watches: &[Vec<usize>],
    initial: impl IntoIterator<Item = usize>,
    mut removed: impl FnMut(usize, usize, &T),
) -> bool {
    let mut queue: VecDeque<_> = initial.into_iter().collect();
    let mut queued = vec![false; constraints.len()];
    for &i in &queue {
        queued[i] = true;
    }
    while let Some(i) = queue.pop_front() {
        queued[i] = false;
        let c = &constraints[i];
        let (a, b) = if c.left < c.right {
            let (low, high) = domains.split_at_mut(c.right);
            (&mut low[c.left], &mut high[0])
        } else {
            let (low, high) = domains.split_at_mut(c.left);
            (&mut high[0], &mut low[c.right])
        };
        let old = (a.len(), b.len());
        filter(
            a,
            c.left,
            |x| b.iter().any(|y| (c.accepts)(x, y)),
            &mut removed,
        );
        filter(
            b,
            c.right,
            |y| a.iter().any(|x| (c.accepts)(x, y)),
            &mut removed,
        );
        if a.is_empty() || b.is_empty() {
            return false;
        }
        for (k, changed) in [(c.left, a.len() != old.0), (c.right, b.len() != old.1)] {
            if changed {
                for &j in &watches[k] {
                    if j != i && !queued[j] {
                        queued[j] = true;
                        queue.push_back(j);
                    }
                }
            }
        }
    }
    true
}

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
