//! The resident tier-two memo: encoded outputs under their equivalence
//! keys, bounded by a [`MemoBudget`] and evicted least recently used. An
//! entry is derived state: losing it costs a rerun of its producer, never
//! a wrong answer.

use std::collections::{BTreeMap, BTreeSet};
use std::num::NonZeroUsize;
use std::sync::{Arc, Mutex, OnceLock, PoisonError};

use worth_relational::MemoCursor;
use worth_value::Value;

use super::waits::Waits;
use crate::Error;

/// How many memoized outputs one home keeps, resident and durable. A
/// recording past the resident budget evicts the entry used least recently
/// first, so memory never holds more than `max_entries` outputs. Durable
/// rows past theirs are retired by storage maintenance, the oldest saved
/// first
/// ([`retire_memos_within_budget`](crate::HomeStorage::retire_memos_within_budget)).
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct MemoBudget {
    max_entries: NonZeroUsize,
    max_durable_rows: u64,
}

const DEFAULT_ENTRIES: NonZeroUsize = NonZeroUsize::MIN.saturating_add(4095);
const DEFAULT_DURABLE_ROWS: u64 = 1 << 16;

impl MemoBudget {
    /// At most `max_entries` resident outputs, and 65,536 durable rows.
    pub const fn entries(max_entries: NonZeroUsize) -> Self {
        Self {
            max_entries,
            max_durable_rows: DEFAULT_DURABLE_ROWS,
        }
    }

    /// This budget, retaining at most `max_durable_rows` durable rows.
    pub const fn durable_rows(self, max_durable_rows: u64) -> Self {
        Self {
            max_durable_rows,
            ..self
        }
    }

    pub const fn max_durable_rows(self) -> u64 {
        self.max_durable_rows
    }

    pub const fn max_entries(self) -> NonZeroUsize {
        self.max_entries
    }
}

impl Default for MemoBudget {
    /// 4096 resident outputs and 65,536 durable rows.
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
    /// Its number on the store's clock when it was computed here. An answer
    /// read back from a durable memo has none.
    pub(crate) publication: Option<u64>,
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
    waits: Waits<FlightKey>,
    by_use: BTreeMap<u64, [u8; 32]>,
    tick: u64,
    stats: MemoStats,
    pub(crate) samples: super::stats::Samples,
    swept: Swept,
}

/// How far the sweep of the durable rows has come. A step holds no lock, so
/// of those begun at one place only the first to finish moves it.
#[derive(Clone, Copy, Default)]
pub(crate) struct Swept {
    steps: u64,
    pub(crate) last: Option<MemoCursor>,
}

impl MemoStore {
    pub(crate) fn new(budget: MemoBudget) -> Self {
        Self {
            budget,
            entries: BTreeMap::new(),
            flights: BTreeMap::new(),
            waits: Waits::new(),
            by_use: BTreeMap::new(),
            tick: 0,
            stats: MemoStats::default(),
            samples: BTreeMap::new(),
            swept: Swept::default(),
        }
    }

    pub(crate) fn swept(&self) -> Swept {
        self.swept
    }

    /// Ends the step begun at `from`, which stopped at `last`; answers where
    /// the sweep stands.
    pub(crate) fn sweep_stopped(&mut self, from: Swept, last: Option<MemoCursor>) -> Swept {
        if self.swept.steps == from.steps {
            let steps = from.steps + 1;
            self.swept = Swept { steps, last };
        }
        self.swept
    }

    /// The next number on the store's clock, given to no one else.
    pub(crate) fn touch(&mut self) -> u64 {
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

    pub(crate) fn budget(&self) -> MemoBudget {
        self.budget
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

/// One elected producer's run.
struct Flight {
    owner: std::thread::ThreadId,
    /// When the owner was elected, on the store's clock.
    since: u64,
    // Parks synchronous callers until the leader settles: the published
    // output, or `None` when it aborted or published nothing.
    settled: Arc<OnceLock<Option<Arc<Cached>>>>,
}

pub(crate) enum Lookup<'a> {
    Resident(Arc<Cached>),
    Shared(Arc<Cached>),
    Retry,
    Lead(Leader<'a>),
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
        let state = &mut *memo;
        if let Some(flight) = state.flights.get(&key) {
            let settled = flight.settled.clone();
            let leader = |key: &_| state.flights.get(key).map(|f| (f.owner, f.since));
            state.waits.park(owner, key, leader)?;
            drop(memo);
            let output = settled.wait().clone();
            return Ok(output.map_or(Lookup::Retry, Lookup::Shared));
        }
        let since = memo.touch();
        memo.flights.insert(
            key,
            Box::new(Flight {
                owner,
                since,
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
            children: BTreeMap::new(),
        }))
    }

    /// Notes that the calling thread is about to wait for demands it hands
    /// to other workers, and only for those entered through the answer.
    pub(crate) fn fork(store: &Mutex<Self>) -> Result<Forked<'_>, Error> {
        Ok(Forked {
            store,
            parent: std::thread::current().id(),
            since: store.lock()?.touch(),
        })
    }
}

/// A thread's wait for the demands it handed to other workers.
pub(crate) struct Forked<'a> {
    store: &'a Mutex<MemoStore>,
    parent: std::thread::ThreadId,
    since: u64,
}

impl Forked<'_> {
    /// Joins the calling worker to the parent until the answer drops. The
    /// parent's own thread is already the one that waits.
    pub(crate) fn enter(&self) -> Option<Joined<'_>> {
        let worker = std::thread::current().id();
        (worker != self.parent).then(|| {
            let mut memo = self.store.lock().unwrap_or_else(PoisonError::into_inner);
            memo.waits.join(worker, (self.parent, self.since));
            Joined {
                store: self.store,
                worker,
            }
        })
    }
}

pub(crate) struct Joined<'a> {
    store: &'a Mutex<MemoStore>,
    worker: std::thread::ThreadId,
}

impl Drop for Joined<'_> {
    fn drop(&mut self) {
        let mut memo = self.store.lock().unwrap_or_else(PoisonError::into_inner);
        memo.waits.leave(self.worker);
    }
}

/// Only the elected producer can publish. Dropping without an output
/// (including on unwind) lets waiters retry with their own closures.
pub(crate) struct Leader<'a> {
    store: &'a Mutex<MemoStore>,
    key: FlightKey,
    output: Option<Arc<Cached>>,
    children: BTreeMap<[u8; 32], Arc<Cached>>,
}

impl Leader<'_> {
    pub(crate) fn publish(
        mut self,
        output: Arc<Cached>,
        children: BTreeMap<[u8; 32], Arc<Cached>>,
    ) {
        self.children = children;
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
        memo.waits.settled(self.key);
        let output = self.output.take();
        if let (FlightKey::Produce(key), Some(value)) = (self.key, &output) {
            for (child, cached) in std::mem::take(&mut self.children) {
                memo.record(child, cached);
            }
            memo.record(key, value.clone());
        }
        drop(memo);
        // Aborted producers and durable-slot owners release every caller
        // to recheck its own current disclosure and conditional write.
        drop(flight.settled.set(output));
    }
}
