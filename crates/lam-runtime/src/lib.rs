//! Optional services. No tables, queues or domains are allocated by a plain LAM call.
pub use lam_core::machine::Answers;
use std::collections::{HashSet, VecDeque};
use std::hash::Hash;

/// Append-only relation with a delta boundary for fixed-point evaluation.
#[derive(Debug)]
pub struct Table<T> {
    rows: Vec<T>,
    keys: HashSet<T>,
    boundary: usize,
}

impl<T> Default for Table<T> {
    fn default() -> Self {
        Self {
            rows: Vec::new(),
            keys: HashSet::new(),
            boundary: 0,
        }
    }
}

impl<T: Eq + Hash + Clone> Table<T> {
    pub fn insert(&mut self, value: T) -> bool {
        if !self.keys.insert(value.clone()) {
            return false;
        }
        self.rows.push(value);
        true
    }
    pub fn rows(&self) -> &[T] {
        &self.rows
    }
    pub fn delta(&self) -> &[T] {
        &self.rows[self.boundary..]
    }
    pub fn advance(&mut self) {
        self.boundary = self.rows.len();
    }
}

/// Round robin at answer boundaries. Each individual next() must terminate.
#[derive(Default)]
pub struct RoundRobin<I>(VecDeque<I>);
impl<I> FromIterator<I> for RoundRobin<I> {
    fn from_iter<T: IntoIterator<Item = I>>(items: T) -> Self {
        Self(items.into_iter().collect())
    }
}
impl<I: Iterator> Iterator for RoundRobin<I> {
    type Item = I::Item;
    fn next(&mut self) -> Option<Self::Item> {
        while let Some(mut query) = self.0.pop_front() {
            if let Some(answer) = query.next() {
                self.0.push_back(query);
                return Some(answer);
            }
        }
        None
    }
}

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

mod tables;
pub use tables::Tables;

mod domains;
pub use domains::FiniteDomains;
