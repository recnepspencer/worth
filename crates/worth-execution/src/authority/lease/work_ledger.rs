//! An optional count of the work one host call caused, carried by its lease.
//! Nothing that runs reads it, so it decides no admission, ceiling or answer.

use super::ExecutionResourceLease;
use std::{
    borrow::Cow,
    collections::BTreeMap,
    sync::{Arc, Mutex, PoisonError},
};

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
}

/// The identity a ledger files one staged node under. Declared identities
/// hold no control characters, so no two nodes share a joined form.
pub fn staged_work_identity<'a>(stage: Option<&str>, node: &'a str) -> Cow<'a, str> {
    match stage {
        None => Cow::Borrowed(node),
        Some(stage) => Cow::Owned(format!("{stage}\u{1f}{node}")),
    }
}

/// Counts by event and declared identity. It never holds a row or a value.
#[derive(Debug, Default)]
pub struct WorkLedgerSink {
    counts: Mutex<BTreeMap<WorkLedgerEvent, BTreeMap<Box<str>, u64>>>,
}

impl WorkLedgerSink {
    /// Complexity: O(log identities).
    pub fn record(&self, event: WorkLedgerEvent, identity: &str) {
        let mut counts = self.counts.lock().unwrap_or_else(PoisonError::into_inner);
        let counts = counts.entry(event).or_default();
        match counts.get_mut(identity) {
            Some(count) => *count += 1,
            None => {
                counts.insert(identity.into(), 1);
            }
        }
    }

    pub fn count(&self, event: WorkLedgerEvent, identity: &str) -> u64 {
        let counts = self.counts.lock().unwrap_or_else(PoisonError::into_inner);
        counts
            .get(&event)
            .and_then(|counts| counts.get(identity))
            .copied()
            .unwrap_or(0)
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
