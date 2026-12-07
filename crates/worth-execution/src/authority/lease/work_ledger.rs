//! An optional count of the work one host call caused, carried by its lease.
//! Nothing that runs reads it, so it decides no admission, ceiling or answer.

use super::ExecutionResourceLease;
use std::{
    borrow::Cow,
    collections::BTreeMap,
    sync::{Arc, Mutex, PoisonError},
};

mod read_work;
use read_work::ReadWorkCounters;
pub use read_work::{ReadWork, ReadWorkKind};

/// The kinds of work a ledger tells apart.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
pub enum WorkLedgerEvent {
    InvariantEvaluated,
    ProducerEvaluated,
    ProducerCutOff,
    ReadingComputed,
    ReadingCacheHit,
    ManagedIndexUpdated,
    SignalNodeEvaluated,
    SignalBranchNodeRecomputed,
    SignalBranchNodeShared,
    /// One authorization path evaluated against a snapshot.
    AuthorizationPathEvaluated,
    /// Adjacency edges an authorization evaluation inspected.
    AuthorizationEdgeInspected,
    /// An authorization currentness verdict reused for the same snapshot.
    AuthorizationVerdictReused,
    /// Maintained reachability-closure entries an authorization read looked
    /// up: each entry of a range read and each probed pair.
    AuthorizationIndexEntryRead,
    /// An authorization step that named a reachability closure over budget
    /// at the read and walked its relation live instead: the closure's
    /// declared capacity is too small for its graph.
    AuthorizationIndexFallback,
}

/// The identity a ledger files one staged node under. Declared identities
/// hold no control characters, so no two nodes share a joined form.
pub fn staged_work_identity<'a>(stage: Option<&str>, node: &'a str) -> Cow<'a, str> {
    match stage {
        None => Cow::Borrowed(node),
        Some(stage) => Cow::Owned(format!("{stage}\u{1f}{node}")),
    }
}

type Counts = BTreeMap<WorkLedgerEvent, BTreeMap<Box<str>, u64>>;

/// Counts by event and declared identity. It never holds a row or a value.
#[derive(Debug, Default)]
pub struct WorkLedgerSink {
    counts: Mutex<Counts>,
    read_work: ReadWorkCounters,
}

impl WorkLedgerSink {
    /// Record one source visit in constant time without allocating.
    #[inline]
    pub fn record_read_work(&self, kind: ReadWorkKind) {
        self.read_work.record(kind);
    }

    /// Logical graph read counts so far.
    pub fn read_work(&self) -> ReadWork {
        self.read_work.snapshot()
    }

    /// Complexity: O(log identities).
    pub fn record(&self, event: WorkLedgerEvent, identity: &str) {
        self.record_many(event, identity, 1);
    }

    /// Counts `amount` occurrences of `event` at once. Complexity: O(log identities).
    pub fn record_many(&self, event: WorkLedgerEvent, identity: &str, amount: u64) {
        if amount == 0 {
            return;
        }
        let mut counts = self.counts.lock().unwrap_or_else(PoisonError::into_inner);
        let counts = counts.entry(event).or_default();
        match counts.get_mut(identity) {
            Some(count) => *count = count.saturating_add(amount),
            None => {
                counts.insert(identity.into(), amount);
            }
        }
    }

    /// How many times `identity` has recorded `event` on this ledger.
    pub fn count(&self, event: WorkLedgerEvent, identity: &str) -> u64 {
        let counts = self.counts.lock().unwrap_or_else(PoisonError::into_inner);
        counts
            .get(&event)
            .and_then(|counts| counts.get(identity))
            .copied()
            .unwrap_or(0)
    }

    /// Every count so far, copied out sorted by event and identity.
    /// Complexity: O(identities).
    pub fn snapshot(&self) -> WorkLedgerSnapshot {
        let counts = self.counts.lock().unwrap_or_else(PoisonError::into_inner);
        WorkLedgerSnapshot {
            counts: counts.clone(),
            read_work: self.read_work(),
        }
    }

    /// Take the final snapshot of an owned sink without copying identities.
    pub fn into_snapshot(self) -> WorkLedgerSnapshot {
        WorkLedgerSnapshot {
            read_work: self.read_work(),
            counts: self
                .counts
                .into_inner()
                .unwrap_or_else(PoisonError::into_inner),
        }
    }
}

/// A ledger's counts at one moment. Holds identities and counts only.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct WorkLedgerSnapshot {
    counts: Counts,
    read_work: ReadWork,
}

impl WorkLedgerSnapshot {
    /// The work recorded after `earlier` was taken from the same ledger.
    /// Identities whose count did not grow are left out.
    pub fn delta_since(&self, earlier: &Self) -> Self {
        let mut counts = Counts::new();
        for (event, identity, count) in self.entries() {
            let grown = count.saturating_sub(earlier.count(event, identity));
            if grown > 0 {
                let identities = counts.entry(event).or_default();
                identities.insert(identity.into(), grown);
            }
        }
        Self {
            counts,
            read_work: self.read_work.delta_since(earlier.read_work),
        }
    }

    /// Logical graph read counts captured by this snapshot.
    pub const fn read_work(&self) -> ReadWork {
        self.read_work
    }

    /// How many times `identity` recorded `event` in this snapshot.
    pub fn count(&self, event: WorkLedgerEvent, identity: &str) -> u64 {
        self.counts
            .get(&event)
            .and_then(|counts| counts.get(identity))
            .copied()
            .unwrap_or(0)
    }

    /// Each `(event, identity, count)`, sorted by event then identity.
    pub fn entries(&self) -> impl Iterator<Item = (WorkLedgerEvent, &str, u64)> + '_ {
        self.counts.iter().flat_map(|(event, identities)| {
            identities
                .iter()
                .map(move |(identity, count)| (*event, &**identity, *count))
        })
    }
}

impl ExecutionResourceLease<'_> {
    /// Counts this call's work, and every nested call's. A lease that already
    /// has descendants keeps the ledger it was opened with.
    pub fn with_work_ledger(mut self, ledger: Arc<WorkLedgerSink>) -> Self {
        if let Some(node) = Arc::get_mut(&mut self.node) {
            node.work_ledger = Some(ledger);
        }
        self
    }

    /// The call's ledger, when its host asked for one.
    pub fn work_ledger(&self) -> Option<&WorkLedgerSink> {
        self.node.work_ledger.as_deref()
    }
}

#[cfg(test)]
mod tests {
    use super::{ReadWorkKind, WorkLedgerEvent as Event, WorkLedgerSink};

    #[test]
    fn delta_since_keeps_only_work_recorded_after_the_earlier_snapshot() {
        let sink = WorkLedgerSink::default();
        sink.record(Event::InvariantEvaluated, "stock");
        sink.record(Event::ManagedIndexUpdated, "by_sku");
        sink.record_read_work(ReadWorkKind::RecordProbe);
        let before = sink.snapshot();
        sink.record(Event::InvariantEvaluated, "stock");
        sink.record(Event::ProducerCutOff, "summary");
        sink.record_read_work(ReadWorkKind::IndexEntry);
        sink.record_read_work(ReadWorkKind::ScanEntry);
        let delta = sink.snapshot().delta_since(&before);
        let entries: Vec<_> = delta.entries().collect();
        assert_eq!(
            entries,
            [
                (Event::InvariantEvaluated, "stock", 1),
                (Event::ProducerCutOff, "summary", 1),
            ]
        );
        assert_eq!(delta.read_work().total(), 2);
        assert_eq!(delta.read_work().record_probes, 0);
        assert_eq!(delta.read_work().index_entries, 1);
        assert_eq!(delta.read_work().scan_entries, 1);
    }

    #[test]
    fn consecutive_deltas_sum_to_the_whole_ledger() {
        let sink = WorkLedgerSink::default();
        let start = sink.snapshot();
        sink.record(Event::ReadingComputed, "a");
        let middle = sink.snapshot();
        sink.record(Event::ReadingComputed, "a");
        sink.record(Event::ReadingCacheHit, "a");
        let end = sink.into_snapshot();
        let first = middle.delta_since(&start);
        let second = end.delta_since(&middle);
        for (event, identity, total) in end.entries() {
            let parts = first.count(event, identity) + second.count(event, identity);
            assert_eq!(parts, total);
        }
        assert_eq!(second.count(Event::ReadingComputed, "a"), 1);
    }
}
