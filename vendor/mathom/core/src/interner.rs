//! Name interning: every unique path component is stored once in a single
//! byte buffer. Nodes refer to names as (offset, len) pairs, so 10M nodes
//! with heavily repeated names (node_modules, .git, ...) cost a fraction of
//! per-node Strings.

use std::hash::{DefaultHasher, Hash, Hasher};

/// The buffer is split so that it never has to be copied to grow.
const CHUNK_BITS: u32 = 20;
const CHUNK: usize = 1 << CHUNK_BITS;

/// A reference to an interned name: offset + length into the shared buffer.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub struct NameRef {
    pub off: u32,
    pub len: u16,
}

#[derive(Default)]
pub struct NameInterner {
    /// A name never spans two chunks. `NameRef::off` is chunk and position.
    chunks: Vec<String>,
    map: NameTable,
}

/// Open-addressed set of interned names, 8 bytes a slot: offset, length, and
/// part of the hash with the low bit set to mark the slot as used.
#[derive(Default)]
pub(crate) struct NameTable {
    slots: Vec<u64>,
    used: usize,
}

impl NameTable {
    #[cfg(test)]
    pub(crate) fn len(&self) -> usize {
        self.used
    }

    #[cfg(test)]
    fn is_empty(&self) -> bool {
        self.used == 0
    }

    /// The first empty slot from where `hash` points. There is always one.
    fn vacancy(&self, hash: u64) -> usize {
        let mask = self.slots.len() - 1;
        let mut at = hash as usize & mask;
        while self.slots[at] != 0 {
            at = (at + 1) & mask;
        }
        at
    }
}

fn slot(r: NameRef, hash: u64) -> u64 {
    u64::from(r.off) << 32 | u64::from(r.len) << 16 | (hash >> 48) | 1
}

fn slot_ref(slot: u64) -> NameRef {
    NameRef {
        off: (slot >> 32) as u32,
        len: (slot >> 16) as u16,
    }
}

impl NameInterner {
    pub fn new() -> Self {
        Self::default()
    }

    /// Interns `name`, returning a stable reference. `name` must be at most
    /// u16::MAX bytes (callers batch-truncate before this point).
    pub fn intern(&mut self, name: &str) -> NameRef {
        assert!(name.len() <= u16::MAX as usize);
        if (self.map.used + 1) * 8 > self.map.slots.len() * 7 {
            self.grow();
        }
        let hash = hash_name(name);
        let mask = self.map.slots.len() - 1;
        let mut at = hash as usize & mask;
        loop {
            let found = self.map.slots[at];
            if found == 0 {
                break;
            }
            let r = slot_ref(found);
            if found == slot(r, hash) && usize::from(r.len) == name.len() && self.get(r) == name {
                return r;
            }
            at = (at + 1) & mask;
        }
        let r = self.push(name);
        self.map.slots[at] = slot(r, hash);
        self.map.used += 1;
        r
    }

    fn push(&mut self, name: &str) -> NameRef {
        if self.chunks.last().is_none_or(|c| c.len() + name.len() >= CHUNK) {
            // The first chunk grows as needed, so a small tree stays small.
            let capacity = if self.chunks.is_empty() { 0 } else { CHUNK };
            self.chunks.push(String::with_capacity(capacity));
        }
        let last = self.chunks.len() - 1;
        let off = u32::try_from((last << CHUNK_BITS) + self.chunks[last].len())
            .expect("name buffer exceeded 4 GiB");
        self.chunks[last].push_str(name);
        NameRef {
            off,
            len: name.len() as u16,
        }
    }

    fn grow(&mut self) {
        let size = (self.map.slots.len() * 2).max(64);
        let old = std::mem::replace(&mut self.map.slots, vec![0; size]);
        for entry in old.into_iter().filter(|&s| s != 0) {
            let hash = hash_name(self.get(slot_ref(entry)));
            let at = self.map.vacancy(hash);
            self.map.slots[at] = entry;
        }
    }

    pub fn get(&self, r: NameRef) -> &str {
        if r.len == 0 {
            return "";
        }
        let start = r.off as usize & (CHUNK - 1);
        &self.chunks[(r.off >> CHUNK_BITS) as usize][start..start + r.len as usize]
    }

    pub(crate) fn release_index(&mut self) -> NameTable {
        std::mem::take(&mut self.map)
    }

    /// Offsets in outstanding `NameRef`s survive: contents are unchanged.
    pub(crate) fn shrink_to_fit(&mut self) {
        if let Some(last) = self.chunks.last_mut() {
            last.shrink_to_fit();
        }
        self.chunks.shrink_to_fit();
    }

    /// Total bytes of unique name data stored.
    pub fn bytes_used(&self) -> usize {
        self.chunks.iter().map(String::len).sum()
    }
}

fn hash_name(name: &str) -> u64 {
    let mut h = DefaultHasher::new();
    name.hash(&mut h);
    h.finish()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn interning_same_name_returns_same_ref_and_stores_once() {
        let mut i = NameInterner::new();
        let a = i.intern("node_modules");
        let b = i.intern("node_modules");
        assert_eq!(a, b);
        assert_eq!(i.bytes_used(), "node_modules".len());
        assert_eq!(i.get(a), "node_modules");
    }

    #[test]
    fn distinct_names_get_distinct_refs() {
        let mut i = NameInterner::new();
        let a = i.intern("alpha");
        let b = i.intern("beta");
        assert_ne!(a, b);
        assert_eq!(i.get(a), "alpha");
        assert_eq!(i.get(b), "beta");
        assert_eq!(i.bytes_used(), "alphabeta".len());
    }

    #[test]
    fn empty_name_is_valid() {
        let mut i = NameInterner::new();
        let r = i.intern("");
        assert_eq!(i.get(r), "");
    }

    #[test]
    fn releasing_index_keeps_names_readable() {
        let mut i = NameInterner::new();
        let r = i.intern("node_modules");

        let dead = i.release_index();

        assert_eq!(dead.len(), 1);
        assert!(i.map.is_empty());
        assert_eq!(i.get(r), "node_modules");
    }
}
