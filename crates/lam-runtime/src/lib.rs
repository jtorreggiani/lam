//! Optional services. No tables, queues or domains are allocated by a plain LAM call.
pub use lam_core::machine::Answers;
use std::collections::VecDeque;

mod domains;
mod tables;

pub use domains::{propagate, Arc, FiniteDomains};
pub use tables::{Table, Tables};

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
