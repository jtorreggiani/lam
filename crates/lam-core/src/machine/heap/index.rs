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
                ranked.push((cost, r as usize, keys, counts.len()));
            }
        }
        ranked.sort_by(|a, b| a.0.total_cmp(&b.0));
        // Bound memory amplification on wide relations.
        ranked
            .into_iter()
            .take(3)
            .map(|(_, arg, keys, distinct)| Self::new(arg, keys, distinct))
            .collect()
    }

    fn new(arg: usize, keys: Vec<u64>, distinct: usize) -> Self {
        // The ranking pass already counted distinct non-wildcard keys.
        // Fill a dense index directly instead of building a second hash
        // table and then copying it. Keep mixed types in a sparse index.
        let mut concrete = keys.iter().copied().filter(|&key| key != ANY_KEY);
        let first = Cell(concrete.next().expect("at least two keys"));
        let tag = first.tag();
        let (mut min, mut max) = (first.int(), first.int());
        let dense = matches!(tag, TAG_INT | TAG_ATM)
            && concrete.all(|key| {
                let value = Cell(key);
                min = min.min(value.int());
                max = max.max(value.int());
                value.tag() == tag && max - min < 2 * distinct as i64
            });
        let mut buckets = if dense {
            Buckets::Dense(tag, min, vec![END; (max - min + 1) as usize])
        } else {
            Buckets::Sparse(FxHashMap::with_capacity_and_hasher(
                distinct,
                Default::default(),
            ))
        };
        let mut wildcard = END;
        let mut next = vec![END; keys.len()];
        for (i, key) in keys.into_iter().enumerate().rev() {
            let slot = if key == ANY_KEY {
                &mut wildcard
            } else {
                match &mut buckets {
                    Buckets::Dense(_, base, table) => {
                        &mut table[(Cell(key).int() - *base) as usize]
                    }
                    Buckets::Sparse(map) => map.entry(key).or_insert(END),
                }
            };
            next[i] = std::mem::replace(slot, i as u32);
        }
        Self {
            arg,
            buckets,
            next,
            wildcard,
        }
    }

    // Without wildcards the first index needs no merge. Retain its
    // chain for retries instead of looking up a non-unique key twice.
    #[inline(always)]
    pub(super) fn primary(
        &self,
        m: &Tagged<impl Host>,
    ) -> Option<(u32, Option<(u32, Candidates)>)> {
        if self.wildcard != END {
            return None;
        }
        let key = arg_key(&m.uf, m.deref(m.registers[self.arg]))?;
        let i = self.lookup(key);
        let retry = match self.next.get(i as usize).copied() {
            None | Some(END) => None,
            Some(j) => Some((j, Candidates::Indexed(0, self.next[j as usize], END))),
        };
        Some((i, retry))
    }

    #[inline(always)]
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
    Mask(u64),
    Scan(u32, Option<u64>),
    Indexed(usize, u32, u32),
}

impl Candidates {
    #[inline]
    pub(super) fn new(m: &Tagged<impl Host>, pred: &Pred) -> Self {
        for (id, index) in pred.indexes.iter().enumerate() {
            if let Some(key) = arg_key(&m.uf, m.deref(m.registers[index.arg])) {
                return Self::Indexed(id, index.lookup(key), index.wildcard);
            }
        }
        // A zero-arity predicate owns no live argument registers.
        let key = (pred.width != 0)
            .then(|| arg_key(&m.uf, m.deref(m.registers[pred.scan_arg as usize])))
            .flatten();
        Self::Scan(0, key)
    }

    #[inline]
    pub(super) fn take(&mut self, pred: &Pred) -> Option<u32> {
        match self {
            Self::Mask(bits) => {
                if *bits == 0 {
                    return None;
                }
                let i = bits.trailing_zeros();
                *bits &= *bits - 1;
                Some(i)
            }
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

// A compact secondary index for small clause sets. One bit per clause
// lets retries iterate in source order without materializing candidates.
#[derive(Debug)]
pub(super) struct MaskIndex {
    arg: usize,
    list_head: bool,
    first: [u32; 32],
    retries: [u64; 32],
}

fn element_key(op: &Op, arg: u32) -> u64 {
    let Op::Head { hops, .. } = op else {
        return ANY_KEY;
    };
    let Some(i) = hops.iter().position(|h| {
        matches!(*h,
        HOp::GetList { loc: Loc::Reg(r) } if r == arg)
    }) else {
        return ANY_KEY;
    };
    match hops[i + 1] {
        HOp::UAtom { atom } => Cell::atm(atom).0,
        HOp::UInt { val } => Cell::immediate(val).0,
        HOp::UVar { off } => {
            // Only nested patterns generate a get on the hidden field slot.
            for h in &hops[i + 2..] {
                match *h {
                    HOp::GetStruct {
                        loc: Loc::Slot(s),
                        fun,
                        arity,
                    } if s == off => return Cell::fun(fun, arity as usize).0,
                    HOp::GetList { loc: Loc::Slot(s) } if s == off => return LIS_KEY,
                    _ => {}
                }
            }
            ANY_KEY
        }
        _ => ANY_KEY,
    }
}

impl MaskIndex {
    // Collisions only retain extra candidates. Every candidate still
    // matches its complete head. Include the functor id for structure keys.
    fn bucket(key: u64) -> usize {
        let payload = if Cell(key).tag() == TAG_FUN {
            Cell(key).fun_atom() as usize
        } else {
            Cell(key).addr()
        };
        payload.wrapping_add(Cell(key).tag() as usize * 7) & 31
    }

    pub(super) fn build(pred: &Pred, ops: &[Op]) -> Option<Box<Self>> {
        if !(3..=64).contains(&pred.clauses.len()) || matches!(pred.width, 0 | u32::MAX) {
            return None;
        }
        let mut best = None;
        let mut min_cost = usize::MAX;
        for list_head in [true, false] {
            if !list_head && !pred.indexes.is_empty() {
                continue;
            }
            for arg in 0..pred.width.min(8) {
                let mut masks = [0u64; 32];
                let mut wild = 0;
                for (i, &pc) in pred.clauses.iter().enumerate() {
                    let op = &ops[pc as usize];
                    let key = if list_head {
                        element_key(op, arg)
                    } else {
                        head_key(op, arg)
                    };
                    if key == ANY_KEY {
                        wild |= 1u64 << i;
                    } else {
                        masks[Self::bucket(key)] |= 1u64 << i;
                    }
                }
                if masks.iter().filter(|&&bits| bits != 0).count() < 2 {
                    continue;
                }
                let cost = masks
                    .iter()
                    .map(|m| m.count_ones() as usize * (m | wild).count_ones() as usize)
                    .sum::<usize>()
                    + wild.count_ones() as usize * pred.clauses.len();
                if cost < min_cost {
                    min_cost = cost;
                    // Resolve the first address once, keeping later matches
                    // as an ordered set of clause indices for backtracking.
                    let mut first = [END; 32];
                    for (i, mask) in masks.iter_mut().enumerate() {
                        *mask |= wild;
                        if *mask != 0 {
                            first[i] = pred.clauses[mask.trailing_zeros() as usize];
                            *mask &= *mask - 1;
                        }
                    }
                    best = Some(Box::new(Self {
                        arg: arg as usize,
                        list_head,
                        first,
                        retries: masks,
                    }));
                }
            }
        }
        best
    }

    #[inline(always)]
    pub(super) fn lookup(&self, m: &Tagged<impl Host>) -> Option<(u32, u64)> {
        let mut value = m.deref(m.registers[self.arg]);
        if self.list_head {
            if value.tag() != TAG_LIS {
                return None;
            }
            value = m.deref(m.uf[value.addr()]);
        }
        let key = arg_key(&m.uf, value)?;
        let bucket = Self::bucket(key);
        Some((self.first[bucket], self.retries[bucket]))
    }
}
