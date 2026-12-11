//! Where a source's keys sit in its tree. By default every key is its own
//! tree entry. A source laid out in shared entries keeps several keys in
//! one entry, as an entity keeps its fields in one bundle, and still tracks
//! each key on its own: a read depends on its key's part of the entry, so
//! a write to another part wakes no reader of this one, and an entry holds
//! any number of keys. A scan may read one part of every entry in its
//! range, as a rollup reads one field of every entity, and then depends on
//! the producers of that part alone.

use worth_id::Stamp;
use worth_ptree::Stamped;

/// How the keys of one source map onto the entries of its tree.
///
/// A key's entry must sort at or before it, with no other entry between
/// them, so a range read over keys covers the entries holding them.
pub struct SourceLayout<K, R> {
    entry: fn(&K) -> K,
    part: fn(&R, &K) -> Option<Stamp>,
    alike: fn(&K, &K) -> bool,
}

impl<K, R> Clone for SourceLayout<K, R> {
    fn clone(&self) -> Self {
        *self
    }
}

impl<K, R> Copy for SourceLayout<K, R> {}

impl<K: Clone, R: Stamped> SourceLayout<K, R> {
    /// Every key its own entry, its row the whole entry.
    pub fn whole() -> Self {
        Self {
            entry: K::clone,
            part: |row, _| Some(row.stamp()),
            alike: |_, _| true,
        }
    }
}

impl<K, R> SourceLayout<K, R> {
    /// Keys sharing entries: `entry` names the tree entry holding a key,
    /// and `part` the stamp of that key's part of an entry, `None` when
    /// the entry holds nothing for it. A part is stamped by the commit
    /// that last wrote it, whatever was written to the rest of its entry.
    /// `alike` answers whether two keys are the same part of their entries,
    /// as the same field of two entities are.
    pub fn shared(
        entry: fn(&K) -> K,
        part: fn(&R, &K) -> Option<Stamp>,
        alike: fn(&K, &K) -> bool,
    ) -> Self {
        Self { entry, part, alike }
    }

    /// The tree entry holding `key`.
    pub(crate) fn entry(&self, key: &K) -> K {
        (self.entry)(key)
    }

    /// The stamp of `key`'s part of `row`, its entry; `None` if absent.
    pub(crate) fn part(&self, row: &R, key: &K) -> Option<Stamp> {
        (self.part)(row, key)
    }

    /// Whether `key` is the part `like` names, in its own entry.
    pub(crate) fn alike(&self, like: &K, key: &K) -> bool {
        (self.alike)(like, key)
    }
}
