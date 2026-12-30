use hashbrown::{hash_table, HashTable};
use std::collections::{HashMap, HashSet};
use std::hash::{BuildHasher, Hash, RandomState};

/// Append-only relation with a delta boundary for fixed-point evaluation.
#[derive(Debug)]
pub struct Table<T> {
    rows: Vec<T>,
    // Append-only storage keeps indices stable even when the vector grows.
    index: HashTable<usize>,
    row_hashes: Vec<u64>,
    hashes: RandomState,
    boundary: usize,
}

impl<T> Default for Table<T> {
    fn default() -> Self {
        Self {
            rows: Vec::new(),
            index: HashTable::new(),
            row_hashes: Vec::new(),
            hashes: RandomState::new(),
            boundary: 0,
        }
    }
}

impl<T> Table<T> {
    pub fn insert(&mut self, value: T) -> bool
    where
        T: Eq + Hash,
    {
        // Growing the index can now relocate entries without visiting row
        // payloads. A hash match alone never establishes equality.
        let hash = self.hashes.hash_one(&value);
        let entry = self.index.entry(
            hash,
            |&i| self.row_hashes[i] == hash && self.rows[i] == value,
            |&i| self.row_hashes[i],
        );
        let hash_table::Entry::Vacant(slot) = entry else {
            return false;
        };
        self.rows.push(value);
        self.row_hashes.push(hash);
        slot.insert(self.rows.len() - 1);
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

/// Incremental positive tables with a fixed set of consumers. A consumer
/// identifies one input position of a rule, including repeated inputs.
/// Register all consumers before evaluation and keep the rules fixed.
pub struct Tables<T, W> {
    data: HashMap<String, Table<T>>,
    consumers: HashMap<String, Vec<(String, W)>>,
    active: Vec<String>,
    started: bool,
}

impl<T, W> Default for Tables<T, W> {
    fn default() -> Self {
        Self {
            data: HashMap::new(),
            consumers: HashMap::new(),
            active: vec![],
            started: false,
        }
    }
}

impl<T: Eq + Hash, W> Tables<T, W> {
    /// Schedule this consumer on changes to name. Its answers all go
    /// to output, so resolve the destination once per wakeup.
    pub fn watch(&mut self, name: String, output: String, consumer: W) -> Result<(), &'static str> {
        if self.started {
            return Err("cannot change dependencies after evaluation");
        }
        self.consumers
            .entry(name)
            .or_default()
            .push((output, consumer));
        Ok(())
    }

    pub fn insert(&mut self, name: String, row: T) -> bool {
        self.insert_named(&name, row)
    }

    /// Reuse an interned relation name. An active relation already owns
    /// its table key and a pending wakeup.
    pub fn insert_named(&mut self, name: &str, row: T) -> bool {
        let table = match self.data.get_mut(name) {
            Some(table) => table,
            None => self.data.entry(name.to_owned()).or_default(),
        };
        let idle = table.delta().is_empty();
        if !table.insert(row) {
            return false;
        }
        if idle {
            self.active.push(name.to_owned());
        }
        true
    }

    pub fn into_rows(self) -> impl Iterator<Item = (String, Vec<T>)> {
        self.data.into_iter().map(|(k, t)| (k, t.rows))
    }

    pub fn rows(&self, name: &str) -> &[T] {
        self.data.get(name).map_or(&[], Table::rows)
    }

    /// Partition combinations by the first changed input. Earlier inputs
    /// must be old, later ones may be old or new.
    pub fn input(&self, name: &str, position: usize, changed: usize) -> &[T] {
        let Some(t) = self.data.get(name) else {
            return &[];
        };
        match position.cmp(&changed) {
            std::cmp::Ordering::Less => &t.rows[..t.boundary],
            std::cmp::Ordering::Equal => t.delta(),
            std::cmp::Ordering::Greater => t.rows(),
        }
    }

    /// Read a frozen round and publish answers together. Errors leave
    /// that round pending so a caller may retry without losing inputs.
    pub fn saturate<E>(
        &mut self,
        mut run: impl FnMut(&Self, &W, &mut dyn FnMut(T)) -> Result<(), E>,
    ) -> Result<(), E> {
        self.started = true;
        while !self.active.is_empty() {
            let mut next = HashMap::<String, HashSet<T>>::new();
            for name in &self.active {
                for (output, work) in self.consumers.get(name).into_iter().flatten() {
                    let rows = next.entry(output.clone()).or_default();
                    run(self, work, &mut |row| {
                        rows.insert(row);
                    })?;
                }
            }
            for name in self.active.drain(..) {
                self.data.get_mut(&name).unwrap().advance();
            }
            for (key, rows) in next {
                let table = self.data.entry(key.clone()).or_default();
                for row in rows {
                    table.insert(row);
                }
                if !table.delta().is_empty() {
                    self.active.push(key);
                }
            }
        }
        Ok(())
    }
}
