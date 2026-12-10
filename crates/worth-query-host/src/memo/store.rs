//! The resident tier-two memo: encoded outputs under their equivalence
//! keys, bounded by a [`MemoBudget`] and evicted least recently used. An
//! entry is derived state: losing it costs a rerun of its producer, never
//! a wrong answer.

use std::collections::BTreeMap;
use std::num::NonZeroUsize;

use worth_value::Value;

/// How many memoized outputs one home keeps resident. A recording past
/// the budget evicts the entry used least recently first, so the memo
/// never holds more than `max_entries` outputs.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct MemoBudget {
    max_entries: NonZeroUsize,
}

const DEFAULT_ENTRIES: NonZeroUsize = NonZeroUsize::MIN.saturating_add(4095);

impl MemoBudget {
    /// At most `max_entries` resident outputs.
    pub const fn entries(max_entries: NonZeroUsize) -> Self {
        Self { max_entries }
    }

    pub const fn max_entries(self) -> NonZeroUsize {
        self.max_entries
    }
}

impl Default for MemoBudget {
    /// 4096 resident outputs.
    fn default() -> Self {
        Self::entries(DEFAULT_ENTRIES)
    }
}

/// What the memo holds and has done since the home opened: the resident
/// count it is bounded by, the hits, misses and evictions that explain its
/// reuse, and how often footprint versions restarted (every key moving at
/// once) because a previous commit could not be diffed against.
// v2-guard: plain-data
#[derive(Clone, Copy, Debug, Default, Eq, PartialEq)]
pub struct MemoStats {
    pub resident: usize,
    pub hits: u64,
    pub misses: u64,
    pub evictions: u64,
    pub restarts: u64,
}

struct Entry {
    output: Value,
    used: u64,
}

/// The resident entries, by key and by last use.
pub(crate) struct MemoStore {
    budget: MemoBudget,
    entries: BTreeMap<[u8; 32], Entry>,
    by_use: BTreeMap<u64, [u8; 32]>,
    tick: u64,
    stats: MemoStats,
}

impl MemoStore {
    pub(crate) fn new(budget: MemoBudget) -> Self {
        Self {
            budget,
            entries: BTreeMap::new(),
            by_use: BTreeMap::new(),
            tick: 0,
            stats: MemoStats::default(),
        }
    }

    fn touch(&mut self) -> u64 {
        self.tick = self.tick.saturating_add(1);
        self.tick
    }

    /// The output under `key`, counted as a hit and made most recent; a
    /// miss is counted when there is none.
    pub(crate) fn hit(&mut self, key: &[u8; 32]) -> Option<Value> {
        let now = self.touch();
        let Some(entry) = self.entries.get_mut(key) else {
            self.stats.misses += 1;
            return None;
        };
        self.by_use.remove(&entry.used);
        entry.used = now;
        self.by_use.insert(now, *key);
        self.stats.hits += 1;
        Some(entry.output.clone())
    }

    /// Records `output` under `key`, evicting least recently used entries
    /// until the budget holds.
    pub(crate) fn record(&mut self, key: [u8; 32], output: Value) {
        let used = self.touch();
        if let Some(previous) = self.entries.insert(key, Entry { output, used }) {
            self.by_use.remove(&previous.used);
        }
        self.by_use.insert(used, key);
        while self.entries.len() > self.budget.max_entries.get() {
            let Some((_, oldest)) = self.by_use.pop_first() else {
                break;
            };
            self.entries.remove(&oldest);
            self.stats.evictions += 1;
        }
    }

    /// The counts, with `restarts` from the footprint clock.
    pub(crate) fn stats(&self, restarts: u64) -> MemoStats {
        MemoStats {
            resident: self.entries.len(),
            restarts,
            ..self.stats
        }
    }
}
