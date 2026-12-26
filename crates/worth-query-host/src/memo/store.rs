//! The resident tier-two memo: encoded outputs under their equivalence
//! keys, bounded by a [`MemoBudget`] and evicted least recently used. An
//! entry is derived state: losing it costs a rerun of its producer, never
//! a wrong answer.

use std::collections::{BTreeMap, BTreeSet};
use std::num::NonZeroUsize;
use std::sync::{Arc, Mutex, PoisonError};

use worth_id::CommitId;
use worth_relational::MemoCursor;
use worth_signal::{FlightTable, FlightTicket, Joined, Once};
use worth_value::Value;

use super::stored::MemoBinding;
use super::Dependency;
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
    pub(crate) from: CommitId,
    pub(crate) value: Value,
    pub(crate) dependencies: BTreeSet<Dependency>,
    pub(crate) inputs: BTreeSet<super::stored::Input>,
}

struct Entry {
    output: Arc<Cached>,
    used: u64,
}

/// The resident entries, by key and by last use, and the flights under way.
pub(crate) struct MemoStore {
    budget: MemoBudget,
    entries: BTreeMap<[u8; 32], Entry>,
    /// Computing and saving share one table, so one check sees every wait.
    flights: FlightTable<FlightKey, Landed, Once<Waiter>>,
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
    /// The log position readers were shown as the pass under way began.
    began: u64,
    /// Where the last pass began, if it ended within the budget: until the
    /// log moves past it, another pass would retire nothing.
    settled: Option<u64>,
}

impl Swept {
    /// Whether the rows as of log position `end` still owe a sweep.
    pub(crate) fn owed(self, end: u64) -> bool {
        self.settled != Some(end)
    }
}

impl MemoStore {
    pub(crate) fn new(budget: MemoBudget) -> Self {
        Self {
            budget,
            entries: BTreeMap::new(),
            flights: FlightTable::once(),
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

    /// Ends the step begun at `from` with the log shown to `shown`, which
    /// stopped at `last`, `within` its budget or not; answers where the sweep
    /// stands.
    pub(crate) fn sweep_stopped(
        &mut self,
        (from, shown): (Swept, u64),
        last: Option<MemoCursor>,
        within: bool,
    ) -> Swept {
        if self.swept.steps == from.steps {
            let began = from.last.map_or(shown, |_| from.began);
            self.swept = Swept {
                steps: from.steps + 1,
                last,
                began,
                settled: (last.is_none() && within).then_some(began),
            };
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

/// The thread a wait blocks. All execution stays on the caller, including
/// retries after a flight that landed nothing.
type Waiter = std::thread::ThreadId;

/// What a flight does. The two never share a key, so a leader that saves
/// its own result never waits for itself.
#[derive(Clone, Copy, Eq, PartialEq, Ord, PartialOrd)]
pub(crate) enum FlightKey {
    /// Computing one reading for one posture, at the versions its key names.
    Produce([u8; 32]),
    /// Writing one durable slot, whichever commits its writers are on.
    Save(MemoBinding),
}

/// What a flight leaves its waiters.
#[derive(Clone)]
pub(crate) enum Landed {
    Value(Arc<Cached>),
    /// The slot holds a row computed at this commit.
    Saved(CommitId),
}

pub(crate) enum Lookup<'a> {
    Resident(Arc<Cached>),
    Landed(Landed),
    Retry,
    Lead(Leader<'a>),
}

impl MemoStore {
    /// Serves `key` from the resident entries, leads its flight, or waits,
    /// with the store unlocked, for the thread that does.
    pub(crate) fn acquire(store: &Mutex<Self>, key: FlightKey) -> Result<Lookup<'_>, Error> {
        let mut memo = store.lock()?;
        if let FlightKey::Produce(digest) = key
            && let Some(value) = memo.hit(&digest)
        {
            return Ok(Lookup::Resident(value));
        }
        let waiter = std::thread::current().id();
        match memo.flights.join(&key, waiter).map_err(refused)? {
            Joined::Wait(landing) => {
                drop(memo);
                Ok(landing.wait().map_or(Lookup::Retry, Lookup::Landed))
            }
            Joined::Lead(ticket) => {
                if matches!(key, FlightKey::Produce(_)) {
                    memo.stats.misses += 1;
                }
                Ok(Lookup::Lead(Leader {
                    store,
                    ticket: Some(ticket),
                    outcome: None,
                    children: BTreeMap::new(),
                }))
            }
        }
    }

    /// Notes that the calling thread is about to wait for demands it hands
    /// to other workers, and only for those entered through the answer.
    pub(crate) fn fork(store: &Mutex<Self>) -> Result<Forked<'_>, Error> {
        let parent = std::thread::current().id();
        let lineage = store.lock()?.flights.fork(parent);
        Ok(Forked { store, lineage })
    }
}

fn refused(error: worth_signal::Error) -> Error {
    if error == worth_signal::Error::WaitCycle {
        return Error::CyclicProducerDependency;
    }
    worth_relational::Error::Signal(error).into()
}

/// A thread's wait for the demands it handed to other workers.
pub(crate) struct Forked<'a> {
    store: &'a Mutex<MemoStore>,
    lineage: worth_signal::Lineage<Waiter>,
}

impl Forked<'_> {
    /// Counts the calling thread's waits as the parent's until the answer
    /// drops.
    pub(crate) fn enter(&self) -> Entered<'_> {
        let worker = std::thread::current().id();
        let mut memo = self.store.lock().unwrap_or_else(PoisonError::into_inner);
        memo.flights.enter(worker, self.lineage);
        Entered {
            store: self.store,
            worker,
        }
    }
}

pub(crate) struct Entered<'a> {
    store: &'a Mutex<MemoStore>,
    worker: Waiter,
}

impl Drop for Entered<'_> {
    fn drop(&mut self) {
        let mut memo = self.store.lock().unwrap_or_else(PoisonError::into_inner);
        memo.flights.leave(self.worker);
    }
}

/// Only the elected leader can land its flight, as it drops. Dropping it
/// without an outcome (including on unwind) lets waiters retry with their
/// own closures.
pub(crate) struct Leader<'a> {
    store: &'a Mutex<MemoStore>,
    ticket: Option<FlightTicket<FlightKey>>,
    outcome: Option<Landed>,
    children: BTreeMap<[u8; 32], Arc<Cached>>,
}

impl Leader<'_> {
    /// Keeps `output` and the `children` it demanded resident, and hands
    /// `output` to every waiter.
    pub(crate) fn publish(
        mut self,
        output: Arc<Cached>,
        children: BTreeMap<[u8; 32], Arc<Cached>>,
    ) {
        self.children = children;
        self.outcome = Some(Landed::Value(output));
    }

    /// Answers this flight from its durable memo: no producer runs, so the
    /// election is no miss. Kept resident only when `keep`.
    pub(crate) fn recalled(mut self, output: Arc<Cached>, keep: bool) -> Arc<Cached> {
        let mut memo = self.store.lock().unwrap_or_else(PoisonError::into_inner);
        memo.stats.misses = memo.stats.misses.saturating_sub(1);
        drop(memo);
        self.outcome = keep.then(|| Landed::Value(output.clone()));
        output
    }

    /// The slot holds the row computed at `at`, whoever wrote it.
    pub(crate) fn saved(mut self, at: CommitId) {
        self.outcome = Some(Landed::Saved(at));
    }
}

impl Drop for Leader<'_> {
    fn drop(&mut self) {
        let Some(ticket) = self.ticket.take() else {
            return;
        };
        let outcome = self.outcome.take();
        let mut memo = self.store.lock().unwrap_or_else(PoisonError::into_inner);
        if let (FlightKey::Produce(key), Some(Landed::Value(value))) = (ticket.key(), &outcome) {
            for (child, cached) in std::mem::take(&mut self.children) {
                memo.record(child, cached);
            }
            memo.record(*key, value.clone());
        }
        FlightTable::land(&mut memo.flights, ticket, outcome);
    }
}
