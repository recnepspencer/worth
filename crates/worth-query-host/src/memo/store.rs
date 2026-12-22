//! The resident tier-two memo: encoded outputs under their equivalence
//! keys, bounded by a [`MemoBudget`] and evicted least recently used. An
//! entry is derived state: losing it costs a rerun of its producer, never
//! a wrong answer.

use std::collections::{BTreeMap, BTreeSet};
use std::num::NonZeroUsize;
use std::sync::{Arc, Mutex, OnceLock, PoisonError};

use worth_value::Value;

use crate::Error;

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
    /// Reusable readings served by a resident entry, a concurrent producer
    /// or, on a snapshot read, a durable memo.
    pub hits: u64,
    /// Reusable producers elected to run, including unsuccessful attempts.
    pub misses: u64,
    pub evictions: u64,
    pub restarts: u64,
}

/// The producing commit distinguishes reuse after a footprint advance.
pub(crate) struct Cached {
    pub(crate) from: worth_id::CommitId,
    pub(crate) value: Value,
    pub(crate) dependencies: BTreeSet<Dependency>,
}

/// A registered predicate. All pages of one call share its operands.
#[derive(Clone, Copy, Eq, Ord, PartialEq, PartialOrd)]
pub(crate) enum Selector {
    Spatial(&'static str),
    Query(&'static str),
}

/// Owned footprint descriptions survive eviction of every child entry.
#[derive(Clone, Eq, Ord, PartialEq, PartialOrd)]
pub(crate) enum Dependency {
    Reading {
        producer: &'static str,
        relation: Option<&'static str>,
        rows: Option<Vec<worth_id::EntityId>>,
    },
    Incident {
        relation: &'static str,
        owner: worth_id::EntityId,
        incoming: bool,
        limit: usize,
    },
    Output(&'static str, worth_id::EntityId),
    Predicate(Selector, Vec<u8>),
}

struct Entry {
    output: Arc<Cached>,
    used: u64,
}

/// The resident entries, by key and by last use.
pub(crate) struct MemoStore {
    budget: MemoBudget,
    entries: BTreeMap<[u8; 32], Entry>,
    flights: BTreeMap<FlightKey, Box<Flight>>,
    /// Only nested calls can create a cycle between producers.
    dependencies: Vec<(std::thread::ThreadId, FlightKey)>,
    by_use: BTreeMap<u64, [u8; 32]>,
    tick: u64,
    stats: MemoStats,
    pub(crate) samples: super::stats::Samples,
}

impl MemoStore {
    pub(crate) fn new(budget: MemoBudget) -> Self {
        Self {
            budget,
            entries: BTreeMap::new(),
            flights: BTreeMap::new(),
            dependencies: Vec::new(),
            by_use: BTreeMap::new(),
            tick: 0,
            stats: MemoStats::default(),
            samples: BTreeMap::new(),
        }
    }

    fn touch(&mut self) -> u64 {
        self.tick = self.tick.saturating_add(1);
        self.tick
    }

    fn hit(&mut self, key: &[u8; 32]) -> Option<Arc<Cached>> {
        let now = self.touch();
        let entry = self.entries.get_mut(key)?;
        self.by_use.remove(&entry.used);
        entry.used = now;
        self.by_use.insert(now, *key);
        Some(entry.output.clone())
    }

    /// Discard only the candidate we checked outside the lock. A newer
    /// producer may already have replaced it for another commit.
    pub(crate) fn discard(&mut self, key: &[u8; 32], stale: &Arc<Cached>) {
        if let Some(entry) = self.entries.get(key)
            && Arc::ptr_eq(&entry.output, stale)
        {
            self.by_use.remove(&entry.used);
            self.entries.remove(key);
        }
    }

    pub(crate) fn validated_hit(&mut self) {
        self.stats.hits += 1;
    }

    /// Records `output` under `key`, evicting least recently used entries
    /// until the budget holds.
    pub(crate) fn record(&mut self, key: [u8; 32], output: Arc<Cached>) {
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

/// Computation uses the versioned key. Writes to one durable slot must
/// serialize even when the callers are on different commits.
#[derive(Clone, Copy, Eq, PartialEq, Ord, PartialOrd)]
pub(crate) enum FlightKey {
    Produce([u8; 32]),
    Save([u8; 32]),
}

pub(crate) enum Lookup<'a> {
    Resident(Arc<Cached>),
    Shared(Arc<Cached>),
    Retry,
    Lead(Leader<'a>),
}

struct Flight {
    owner: std::thread::ThreadId,
    // Parks synchronous callers until the leader settles: the published
    // output, or `None` when it aborted or published nothing.
    settled: Arc<OnceLock<Option<Arc<Cached>>>>,
}

impl MemoStore {
    pub(crate) fn acquire(store: &Mutex<Self>, key: FlightKey) -> Result<Lookup<'_>, Error> {
        let mut memo = store.lock()?;
        if let FlightKey::Produce(digest) = key
            && let Some(value) = memo.hit(&digest)
        {
            return Ok(Lookup::Resident(value));
        }
        // Identify the calling thread for cycle detection. All execution
        // stays on the caller, including retries after an aborted flight.
        let owner = std::thread::current().id();
        if let Some(producer) = memo.flights.get(&key).map(|f| f.owner) {
            memo.before_wait(owner, key, producer)?;
            let settled = memo.flights.get(&key).map(|f| f.settled.clone());
            drop(memo);
            let output = settled.and_then(|settled| settled.wait().clone());
            return Ok(output.map_or(Lookup::Retry, Lookup::Shared));
        }
        memo.flights.insert(
            key,
            Box::new(Flight {
                owner,
                settled: Arc::default(),
            }),
        );
        if matches!(key, FlightKey::Produce(_)) {
            memo.stats.misses += 1;
        }
        Ok(Lookup::Lead(Leader {
            store,
            key,
            output: None,
        }))
    }

    // Refuse only the call that would close a cycle, including self-waits.
    fn before_wait(
        &mut self,
        caller: std::thread::ThreadId,
        key: FlightKey,
        mut owner: std::thread::ThreadId,
    ) -> Result<(), Error> {
        if !self.flights.values().any(|f| f.owner == caller) {
            return Ok(());
        }
        loop {
            if owner == caller {
                return Err(Error::CyclicProducerDependency);
            }
            let Some((_, next)) = self.dependencies.iter().find(|(id, _)| *id == owner) else {
                break;
            };
            let Some(target) = self.flights.get(next) else {
                break;
            };
            owner = target.owner;
        }
        self.dependencies.push((caller, key));
        Ok(())
    }
}

/// Only the elected producer can publish. Dropping without an output
/// (including on unwind) lets waiters retry with their own closures.
pub(crate) struct Leader<'a> {
    store: &'a Mutex<MemoStore>,
    key: FlightKey,
    output: Option<Arc<Cached>>,
}

impl Leader<'_> {
    pub(crate) fn publish(mut self, output: Arc<Cached>) {
        self.output = Some(output);
    }

    /// Answers this flight from its durable memo: no producer runs, so the
    /// election is no miss. Kept resident only when `keep`.
    pub(crate) fn recalled(mut self, output: Arc<Cached>, keep: bool) -> Arc<Cached> {
        let mut memo = self.store.lock().unwrap_or_else(PoisonError::into_inner);
        memo.stats.misses = memo.stats.misses.saturating_sub(1);
        drop(memo);
        self.output = keep.then(|| output.clone());
        output
    }
}

impl Drop for Leader<'_> {
    fn drop(&mut self) {
        let mut memo = self.store.lock().unwrap_or_else(PoisonError::into_inner);
        let Some(flight) = memo.flights.remove(&self.key) else {
            return;
        };
        memo.dependencies.retain(|(_, key)| *key != self.key);
        let output = self.output.take();
        if let (FlightKey::Produce(key), Some(value)) = (self.key, &output) {
            memo.record(key, value.clone());
        }
        drop(memo);
        // Aborted producers and durable-slot owners release every caller
        // to recheck its own current disclosure and conditional write.
        drop(flight.settled.set(output));
    }
}
