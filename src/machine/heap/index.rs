//! Static clause dispatch. Small predicates retain inline scans. For larger
//! predicates link equal keys in source order and merge in the wildcard chain
//! at retry time, without replicating wildcard clauses across all buckets.
use super::*;

const END: u32 = u32::MAX;

#[derive(Debug)]
enum Buckets {
    Dense(u64, i64, Vec<u32>),
    Sparse(FxHashMap<u64, u32>),
}

#[derive(Debug)]
pub(super) struct Index {
    arg: usize,
    buckets: Buckets,
    next: Vec<u32>,
    wildcard: u32,
}

impl Index {
    pub(super) fn build(pred: &Pred, ops: &[Op]) -> Box<[Self]> {
        if pred.clauses.len() < 8 || matches!(pred.width, 0 | u32::MAX) {
            return Box::default();
        }
        // Rank keys by expected candidate count for a bound argument.
        // A call can bind a different subset of positions on each retry.
        let mut ranked = Vec::new();
        for r in 0..pred.width.min(8) {
            let mut counts = FxHashMap::default();
            let mut wild = 0usize;
            let mut keys = Vec::with_capacity(pred.clauses.len());
            for &pc in &pred.clauses {
                let tag = head_key(&ops[pc as usize], r);
                if tag == ANY_KEY {
                    wild += 1;
                } else {
                    *counts.entry(tag).or_insert(0usize) += 1;
                }
                keys.push(tag);
            }
            if counts.len() >= 2 {
                let weighted: f64 = counts.values().map(|&n| (n as f64).powi(2)).sum();
                let cost = wild as f64 + weighted / (keys.len() - wild) as f64;
                ranked.push((cost, r as usize, keys));
            }
        }
        ranked.sort_by(|a, b| a.0.total_cmp(&b.0));
        // Bound memory amplification on wide relations.
        ranked
            .into_iter()
            .take(3)
            .map(|(_, arg, keys)| Self::new(arg, keys))
            .collect()
    }

    fn new(arg: usize, keys: Vec<u64>) -> Self {
        let mut starts = FxHashMap::default();
        let mut next = vec![END; keys.len()];
        for (i, key) in keys.into_iter().enumerate().rev() {
            next[i] = starts.insert(key, i as u32).unwrap_or(END);
        }
        let wildcard = starts.remove(&ANY_KEY).unwrap_or(END);
        // Interned atom IDs and small integers both have contiguous payloads.
        // Keep the tag in the index so equal payloads never alias.
        let tag = Cell(*starts.keys().next().expect("at least two keys")).tag();
        let buckets =
            if matches!(tag, TAG_INT | TAG_ATM) && starts.keys().all(|&k| Cell(k).tag() == tag) {
                let min = starts
                    .keys()
                    .map(|&k| Cell(k).int())
                    .min()
                    .expect("at least two keys");
                let max = starts
                    .keys()
                    .map(|&k| Cell(k).int())
                    .max()
                    .expect("at least two keys");
                if max - min < 2 * starts.len() as i64 {
                    let mut dense = vec![END; (max - min + 1) as usize];
                    for (k, v) in starts {
                        dense[(Cell(k).int() - min) as usize] = v;
                    }
                    Buckets::Dense(tag, min, dense)
                } else {
                    Buckets::Sparse(starts)
                }
            } else {
                Buckets::Sparse(starts)
            };
        Self {
            arg,
            buckets,
            next,
            wildcard,
        }
    }

    fn lookup(&self, key: u64) -> u32 {
        match &self.buckets {
            Buckets::Dense(tag, min, table) if Cell(key).tag() == *tag => table
                .get((Cell(key).int() - min) as usize)
                .copied()
                .unwrap_or(END),
            Buckets::Dense(..) => END,
            Buckets::Sparse(map) => map.get(&key).copied().unwrap_or(END),
        }
    }
}

#[derive(Clone, Copy, Debug)]
pub(super) enum Candidates {
    Scan(u32, Option<u64>),
    Indexed(usize, u32, u32),
}

impl Candidates {
    #[inline]
    pub(super) fn new(m: &HeapMachine, pred: &Pred) -> Self {
        for (id, index) in pred.indexes.iter().enumerate() {
            if let Some(key) = arg_key(&m.heap, m.deref(m.regs[index.arg])) {
                return Self::Indexed(id, index.lookup(key), index.wildcard);
            }
        }
        // A zero-arity predicate owns no live argument registers.
        let key = (pred.width != 0)
            .then(|| arg_key(&m.heap, m.deref(m.regs[0])))
            .flatten();
        Self::Scan(0, key)
    }

    #[inline]
    pub(super) fn take(&mut self, pred: &Pred) -> Option<u32> {
        match self {
            Self::Scan(pos, key) => {
                while let Some(&tag) = pred.tags.get(*pos as usize) {
                    let i = *pos;
                    *pos += 1;
                    if key_matches(tag, *key) {
                        return Some(i);
                    }
                }
                None
            }
            Self::Indexed(id, exact, wild) => {
                let slot = if *exact < *wild { exact } else { wild };
                let i = *slot;
                if i == END {
                    return None;
                }
                *slot = pred.indexes[*id].next[i as usize];
                Some(i)
            }
        }
    }
}
