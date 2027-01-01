//! The resident tier-two memo: encoded outputs under their equivalence
//! keys, bounded by a [`MemoBudget`] and evicted least recently used. An
//! entry is derived state: losing it costs a rerun of its producer, never
//! a wrong answer.

use std::collections::BTreeMap;

use std::sync::{Arc, Mutex, PoisonError};

pub(super) use super::cached::Cached;
use super::entry::Entry;
use worth_id::CommitId;
use worth_relational::{MemoCursor, ReadingId, ReadingKey, Readings};
use worth_signal::{Joined, OnceFlightTable, OnceFlightTicket};

use super::stored::MemoBinding;

use crate::Error;

pub use worth_home::MemoBudget;

/// What the memo holds and has done since the home opened: the resident
/// count it is bounded by, the hits, misses and evictions that explain its
/// reuse since opening the home.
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
    /// Resident graph lookups, including unsuccessful probes.
    pub lookup_probes: u64,
}

/// The resident entries, by key and by last use, and the flights under way.
// v2-guard: plain-data
pub struct MemoStore {
    pub(super) budget: MemoBudget,
    pub(super) entries: BTreeMap<ReadingId, Entry>,
    pub(super) graph: Arc<Mutex<Readings>>,
    pub(super) meter: Arc<Mutex<crate::memo::ReadingStats>>,
    /// Computing and saving share one table, so one check sees every wait.
    flights: OnceFlightTable<FlightKey, Landed, Waiter>,
    pub(super) by_use: BTreeMap<u64, ReadingId>,
    pub(super) previews: super::previewed::Previews,
    pub(super) checked: super::checked::Checked,
    tick: u64,
    pub(super) stats: MemoStats,
    pub samples: super::stats::Samples,
    swept: Swept,
    /// Only open gestures have slots awaiting adoption.
    pub gestures: BTreeMap<worth_id::BranchId, super::stored::GestureSlots>,
    pub backing: super::backing::Backing,
}

/// How far the sweep of the durable rows has come. A step holds no lock, so
/// of those begun at one place only the first to finish moves it.
#[derive(Clone, Copy, Default)]
// v2-guard: plain-data
pub struct Swept {
    steps: u64,
    pub last: Option<MemoCursor>,
    /// The log position readers were shown as the pass under way began.
    began: u64,
    /// Where the last pass began, if it ended within the budget: until the
    /// log moves past it, another pass would retire nothing.
    settled: Option<u64>,
}

impl Swept {
    /// Whether the rows as of log position `end` still owe a sweep.
    pub fn owed(self, end: u64) -> bool {
        self.settled != Some(end)
    }
}

impl MemoStore {
    pub fn new(
        budget: MemoBudget,
        graph: Arc<Mutex<Readings>>,
        meter: Arc<Mutex<crate::memo::ReadingStats>>,
    ) -> Self {
        Self {
            budget,
            graph,
            meter,
            entries: BTreeMap::new(),
            flights: OnceFlightTable::new(),
            by_use: BTreeMap::new(),
            previews: Default::default(),
            checked: Default::default(),
            tick: 0,
            stats: MemoStats::default(),
            samples: super::stats::Samples::new(),
            swept: Swept::default(),
            gestures: BTreeMap::new(),
            backing: super::backing::Backing::new(budget.max_entries().get()),
        }
    }

    pub fn swept(&self) -> Swept {
        self.swept
    }

    /// Ends the step begun at `from` with the log shown to `shown`, which
    /// stopped at `last`, `within` its budget or not; answers where the sweep
    /// stands.
    pub fn sweep_stopped(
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
    pub fn touch(&mut self) -> u64 {
        self.tick = self.tick.saturating_add(1);
        self.tick
    }

    pub fn recipe_miss(&mut self) {
        self.stats.misses += 1;
    }
    pub fn validated_hit(&mut self) {
        self.stats.hits += 1;
    }

    pub fn budget(&self) -> MemoBudget {
        self.budget
    }

    pub fn stats(&mut self) -> MemoStats {
        self.prune();
        MemoStats {
            resident: self.entries.len(),
            ..self.stats
        }
    }
}

/// The thread a wait blocks. All execution stays on the caller, including
/// retries after a flight that landed nothing.
type Waiter = std::thread::ThreadId;

/// What a flight does. Answering and saving never share a key, so a leader that saves
/// its own result never waits for itself.
#[derive(Clone, Copy, Eq, PartialEq, Ord, PartialOrd)]
pub enum FlightKey {
    /// One audience's question, optionally private to a single request.
    Produce(ReadingKey, Option<u64>),
    /// Writing one durable slot, whichever commits its writers are on.
    Save(MemoBinding),
}

/// What a flight leaves its waiters.
#[derive(Clone)]
pub enum Landed {
    Value(Arc<Cached>),
    /// The slot holds a row computed at this commit.
    Saved(CommitId, Arc<[MemoBinding]>),
}

pub enum Lookup<'a> {
    Landed(Landed),
    Retry,
    Lead(Leader<'a>),
}

impl MemoStore {
    /// Serves `key` from the resident entries, leads its flight, or waits,
    /// with the store unlocked, for the thread that does.
    pub fn acquire<'a>(
        store: &'a Mutex<Self>,
        key: FlightKey,
        cancel: &worth_exec::CancellationToken,
    ) -> Result<Lookup<'a>, Error> {
        let mut memo = store.lock()?;
        let waiter = std::thread::current().id();
        match memo.flights.join(&key, waiter).map_err(refused)? {
            Joined::Wait(landing) => {
                drop(memo);
                let answer = landing.wait_cancellable(cancel, || {
                    let mut memo = store.lock().unwrap_or_else(PoisonError::into_inner);
                    memo.flights.unwait(&key, waiter, &landing);
                })?;
                Ok(answer.map_or(Lookup::Retry, Lookup::Landed))
            }
            Joined::Lead(ticket) => Ok(Lookup::Lead(Leader {
                store,
                ticket: Some(ticket),
                outcome: None,
            })),
        }
    }

    /// Notes that the calling thread is about to wait for demands it hands
    /// to other workers, and only for those entered through the answer.
    pub fn fork(store: &Mutex<Self>) -> Result<Forked<'_>, Error> {
        let parent = std::thread::current().id();
        let lineage = store.lock()?.flights.fork(parent);
        Ok(Forked { store, lineage })
    }
}

fn refused(error: worth_signal::Error) -> Error {
    if error == worth_signal::Error::WaitCycle {
        return crate::error::error_from_inner(crate::error::ErrorInner::CyclicProducerDependency);
    }
    worth_relational::Error::Signal(error).into()
}

/// A thread's wait for the demands it handed to other workers.
pub struct Forked<'a> {
    store: &'a Mutex<MemoStore>,
    lineage: worth_signal::Lineage<Waiter>,
}

impl Forked<'_> {
    /// Counts the calling thread's waits as the parent's until the answer
    /// drops.
    pub fn enter(&self) -> Entered<'_> {
        let worker = std::thread::current().id();
        let mut memo = self.store.lock().unwrap_or_else(PoisonError::into_inner);
        memo.flights.enter(worker, self.lineage);
        Entered {
            store: self.store,
            worker,
        }
    }
}

pub struct Entered<'a> {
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
pub struct Leader<'a> {
    store: &'a Mutex<MemoStore>,
    ticket: Option<OnceFlightTicket<FlightKey>>,
    outcome: Option<Landed>,
}

impl Leader<'_> {
    /// Hands `answer` to every waiter. Keeping it resident is left to the
    /// request that found it.
    pub fn deliver(mut self, answer: Arc<Cached>) {
        self.outcome = Some(Landed::Value(answer));
    }

    /// The slot holds the row computed at `at`, whoever wrote it.
    pub fn saved(mut self, at: CommitId, batch: Arc<[MemoBinding]>) {
        self.outcome = Some(Landed::Saved(at, batch));
    }
}

impl Drop for Leader<'_> {
    fn drop(&mut self) {
        let Some(ticket) = self.ticket.take() else {
            return;
        };
        let outcome = self.outcome.take();
        let mut memo = self.store.lock().unwrap_or_else(PoisonError::into_inner);
        OnceFlightTable::land(&mut memo.flights, ticket, outcome);
    }
}
