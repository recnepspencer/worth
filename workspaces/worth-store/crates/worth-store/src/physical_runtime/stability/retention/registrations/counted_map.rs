use std::cell::Cell;
use std::cmp::Ordering;
use std::collections::BTreeMap;
use std::ops::{Bound, RangeBounds};

// BTreeMap exposes compared keys through Ord, including comparisons made in
// node searches. All callers hold the registry mutex. The measurement itself
// is local to the operation's thread, and leaves each stored key the size of K.
thread_local! {
    static COMPARED: Cell<u64> = const { Cell::new(0) };
}

/// One ordered index with O(log N) point operations, O(log N + visited)
/// range operations and O(N) storage allocated as live keys arrive.
pub(super) struct CountedMap<K, V> {
    entries: BTreeMap<CountedKey<K>, V>,
    probes: Cell<u64>,
    examined: Cell<u64>,
}

#[derive(PartialEq, Eq)]
struct CountedKey<K>(K);

impl<K: Ord> Ord for CountedKey<K> {
    fn cmp(&self, other: &Self) -> Ordering {
        COMPARED.with(|count| count.set(count.get().saturating_add(1)));
        self.0.cmp(&other.0)
    }
}

impl<K: Ord> PartialOrd for CountedKey<K> {
    fn partial_cmp(&self, other: &Self) -> Option<Ordering> {
        Some(self.cmp(other))
    }
}

impl<K, V> Default for CountedMap<K, V> {
    fn default() -> Self {
        Self {
            entries: BTreeMap::new(),
            probes: Cell::new(0),
            examined: Cell::new(0),
        }
    }
}

impl<K: Ord + Copy, V> CountedMap<K, V> {
    pub(super) fn probes(&self) -> u64 {
        self.probes.get()
    }

    pub(super) fn examined(&self) -> u64 {
        self.examined.get()
    }

    pub(super) fn len(&self) -> usize {
        self.entries.len()
    }

    pub(super) fn get(&self, key: &K) -> Option<&V> {
        let probe = Probe::begin(&self.probes, &self.examined);
        let value = self.entries.get(&CountedKey(*key));
        drop(probe);
        value
    }

    pub(super) fn get_mut(&mut self, key: &K) -> Option<&mut V> {
        let _probe = Probe::begin(&self.probes, &self.examined);
        self.entries.get_mut(&CountedKey(*key))
    }

    pub(super) fn get_or_insert_with(&mut self, key: K, insert: impl FnOnce() -> V) -> &mut V {
        let _probe = Probe::begin(&self.probes, &self.examined);
        self.entries.entry(CountedKey(key)).or_insert_with(insert)
    }

    pub(super) fn remove(&mut self, key: &K) -> Option<V> {
        let _probe = Probe::begin(&self.probes, &self.examined);
        self.entries.remove(&CountedKey(*key))
    }

    pub(super) fn first_in(&self, range: impl RangeBounds<K>) -> Option<K> {
        let _probe = Probe::begin(&self.probes, &self.examined);
        let start = range.start_bound().map(|key| CountedKey(*key));
        let end = range.end_bound().map(|key| CountedKey(*key));
        let (key, _) = self.entries.range((start, Bound::Unbounded)).next()?;
        COMPARED.with(|count| count.set(count.get().saturating_add(1)));
        (Bound::Unbounded, end).contains(key).then_some(key.0)
    }

    pub(super) fn keys_in(&self, range: impl RangeBounds<K>) -> Vec<K> {
        let _probe = Probe::begin(&self.probes, &self.examined);
        let start = range.start_bound().map(|key| CountedKey(*key));
        let end = range.end_bound().map(|key| CountedKey(*key));
        self.entries
            .range((start, end))
            .map(|(key, _)| key.0)
            .collect()
    }

    pub(super) fn any_at_or_below(&self, end: K, mut matches: impl FnMut(&V) -> bool) -> bool {
        let _probe = Probe::begin(&self.probes, &self.examined);
        self.entries.range(..=CountedKey(end)).any(|(_, value)| {
            COMPARED.with(|count| count.set(count.get().saturating_add(1)));
            matches(value)
        })
    }
}

struct Probe<'a> {
    examined: &'a Cell<u64>,
    previous: u64,
}

impl<'a> Probe<'a> {
    fn begin(probes: &Cell<u64>, examined: &'a Cell<u64>) -> Self {
        probes.set(probes.get().saturating_add(1));
        Self {
            examined,
            previous: COMPARED.with(|count| count.replace(0)),
        }
    }
}

impl Drop for Probe<'_> {
    fn drop(&mut self) {
        let steps = COMPARED.with(|count| count.replace(self.previous));
        self.examined.set(self.examined.get().saturating_add(steps));
    }
}

#[cfg(test)]
mod tests;
