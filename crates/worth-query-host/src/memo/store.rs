//! The resident tier-two memo: encoded outputs under their equivalence
//! keys, bounded by a [`MemoBudget`] and evicted least recently used. An
//! entry is derived state: losing it costs a rerun of its producer, never
//! a wrong answer.

use std::collections::BTreeMap;
use std::num::NonZeroUsize;
use std::sync::{Arc, Mutex, OnceLock, PoisonError};

use worth_exec::{CancellationSource, ExecutionBudget, ExecutionRequestPolicy, Work};
use worth_id::{CommitSeq, RecoveryEpoch, Stamp};
use worth_signal::{
    AsyncPolicy, Batch, Command, Completion, CompletionToken, Graph, NodeId, Serving, Signal,
};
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
    /// Reusable readings served by a resident entry or a concurrent producer.
    pub hits: u64,
    /// Reusable producers elected to run, including unsuccessful attempts.
    pub misses: u64,
    pub evictions: u64,
    pub restarts: u64,
}

struct Entry {
    output: Arc<Value>,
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
        }
    }

    fn touch(&mut self) -> u64 {
        self.tick = self.tick.saturating_add(1);
        self.tick
    }

    fn hit(&mut self, key: &[u8; 32]) -> Option<Arc<Value>> {
        let now = self.touch();
        let entry = self.entries.get_mut(key)?;
        self.by_use.remove(&entry.used);
        entry.used = now;
        self.by_use.insert(now, *key);
        self.stats.hits += 1;
        Some(Arc::clone(&entry.output))
    }

    pub(crate) fn shared_hit(&mut self) {
        self.stats.hits += 1;
    }

    /// Records `output` under `key`, evicting least recently used entries
    /// until the budget holds.
    pub(crate) fn record(&mut self, key: [u8; 32], output: Arc<Value>) {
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
    Resident(Arc<Value>),
    Shared(Arc<Value>),
    Retry,
    Lead(Leader<'a>),
}

type Reading = Graph<u64, Option<Arc<Value>>>;

struct Flight {
    owner: std::thread::ThreadId,
    graph: Reading,
    request: NodeId,
    // Park synchronous callers until the settled graph is available. Its
    // serving decision is the only source of the shared value.
    settled: Arc<OnceLock<Reading>>,
}

fn work() -> Work {
    Work::new(
        ExecutionRequestPolicy::Serial,
        ExecutionBudget::new(None, None),
        CancellationSource::new().token(),
    )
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
        let signal = worth_relational::Error::Signal;
        if let Some(producer) = memo.flights.get(&key).map(|f| f.owner) {
            memo.before_wait(owner, key, producer)?;
        }
        let flight = match memo.flights.entry(key) {
            std::collections::btree_map::Entry::Occupied(entry) => entry.into_mut(),
            std::collections::btree_map::Entry::Vacant(entry) => {
                let mut graph = Reading::new();
                let once = Signal::request(AsyncPolicy::once(), |_| Ok(None));
                let request = graph.add(once).map_err(signal)?;
                entry.insert(Box::new(Flight {
                    owner,
                    graph,
                    request,
                    settled: Arc::default(),
                }))
            }
        };
        let request = flight.request;
        let read = Signal::derive(move |r| r.get(request).cloned());
        let reader = flight.graph.add(read).map_err(signal)?;
        let report = flight.graph.settle_eager(&work()).map_err(signal)?;
        let [Command::Start { token, .. }] = report.commands() else {
            let settled = flight.settled.clone();
            drop(memo);
            let output = settled.wait().serving(reader).map_err(signal)?;
            return Ok(if let Serving::Ready(Some(value)) = output {
                Lookup::Shared(value.clone())
            } else {
                Lookup::Retry
            });
        };
        if matches!(key, FlightKey::Produce(_)) {
            memo.stats.misses += 1;
        }
        Ok(Lookup::Lead(Leader {
            store,
            key,
            token: token.clone(),
            output: None,
        }))
    }

    // Confined exposes no producer, but a closure can capture another pin.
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
                return Err(Error::unsupported("memo", "cyclic producer dependency"));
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
    token: CompletionToken,
    output: Option<Arc<Value>>,
}

impl Leader<'_> {
    pub(crate) fn publish(mut self, output: Arc<Value>) {
        self.output = Some(output);
    }
}

impl Drop for Leader<'_> {
    fn drop(&mut self) {
        let mut memo = self.store.lock().unwrap_or_else(PoisonError::into_inner);
        let Some(mut flight) = memo.flights.remove(&self.key) else {
            return;
        };
        memo.dependencies.retain(|(_, key)| *key != self.key);
        let mut batch = Batch::new();
        let outcome = self
            .output
            .take()
            .map_or(Completion::Failed, |v| Completion::Succeeded(Some(v)));
        batch.complete(flight.request, self.token.clone(), outcome);
        let stamp = Stamp::new(RecoveryEpoch::FIRST, CommitSeq::new(1));
        if flight.graph.commit(stamp, batch).is_ok()
            && flight.graph.settle_eager(&work()).is_ok()
            && let FlightKey::Produce(key) = self.key
            && let Ok(Serving::Ready(Some(value))) = flight.graph.serving(flight.request)
        {
            memo.record(key, value.clone());
        }
        drop(memo);
        // Aborted producers and durable-slot owners release every caller
        // to recheck its own current disclosure and conditional write.
        drop(flight.settled.set(flight.graph));
    }
}
