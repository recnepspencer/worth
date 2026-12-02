//! The Transaction Waterfall: what the Home's transaction tap reported while
//! the session could read the whole product. Withholding clears it.
use std::collections::{BTreeMap, VecDeque};

use worth_query_host::facade::diagnostics::{
    TransactionEvent, TransactionKind, TransactionOutcome, TransactionTapGuard,
};

/// The newest transactions the waterfall keeps.
pub const WATERFALL_CAPACITY: usize = 512;

#[derive(Clone, Debug, Default)]
pub struct Waterfall {
    events: VecDeque<TransactionEvent>,
    latest_seq: u64,
    dropped_total: u64,
    withheld: bool,
}

impl Waterfall {
    /// Kept events, oldest first.
    pub fn events(&self) -> impl DoubleEndedIterator<Item = &TransactionEvent> {
        self.events.iter()
    }

    pub fn len(&self) -> usize {
        self.events.len()
    }

    pub fn is_empty(&self) -> bool {
        self.events.is_empty()
    }

    /// The session lacked whole-product read authority at the last refresh.
    pub fn is_withheld(&self) -> bool {
        self.withheld
    }

    /// Events the tap's ring overwrote before they were read.
    pub fn dropped_total(&self) -> u64 {
        self.dropped_total
    }

    /// Highest transaction sequence drained so far; stays monotonic across [`Self::clear`].
    pub fn latest_seq(&self) -> u64 {
        self.latest_seq
    }

    /// Clears displayed events while keeping `latest_seq` monotonic so old events do not replay.
    pub fn clear(&mut self) {
        self.events.clear();
    }

    /// Kept events `filter` admits, newest first.
    pub fn filtered(&self, filter: TransactionFilter) -> Vec<&TransactionEvent> {
        self.events.iter().rev().filter(|event| filter.admits(event)).collect()
    }

    pub fn event(&self, seq: u64) -> Option<&TransactionEvent> {
        self.events.iter().find(|event| event.seq == seq)
    }

    /// Managed-index updates across every kept event, by declared index.
    pub fn index_updates(&self) -> BTreeMap<String, u64> {
        let mut totals = BTreeMap::new();
        for event in &self.events {
            for (index, count) in &event.work_ledger.managed_index_updates {
                *totals.entry(index.clone()).or_insert(0) += count;
            }
        }
        totals
    }

    pub(crate) fn drain(&mut self, tap: &TransactionTapGuard) {
        let batch = tap.drain_since(self.latest_seq);
        self.withheld = false;
        self.latest_seq = self.latest_seq.max(batch.latest_seq);
        self.dropped_total = batch.dropped_total;
        self.events.extend(batch.events);
        while self.events.len() > WATERFALL_CAPACITY {
            self.events.pop_front();
        }
    }

    pub(crate) fn withhold(&mut self) {
        *self = Self { withheld: true, ..Self::default() };
    }
}

#[derive(Clone, Copy, Debug, Default, Eq, PartialEq)]
pub enum TransactionFilter {
    #[default]
    All,
    Committed,
    Refused,
    Actions,
    Batches,
    Branches,
}

impl TransactionFilter {
    pub const ALL: [Self; 6] = [
        Self::All,
        Self::Committed,
        Self::Refused,
        Self::Actions,
        Self::Batches,
        Self::Branches,
    ];

    pub const fn label(self) -> &'static str {
        match self {
            Self::All => "All",
            Self::Committed => "Committed",
            Self::Refused => "Refused",
            Self::Actions => "Actions",
            Self::Batches => "Batches",
            Self::Branches => "Branches",
        }
    }

    pub fn admits(self, event: &TransactionEvent) -> bool {
        let committed = matches!(event.outcome, TransactionOutcome::Committed { .. });
        match self {
            Self::All => true,
            Self::Committed => committed,
            Self::Refused => !committed,
            Self::Actions => event.kind == TransactionKind::Action,
            Self::Batches => event.kind == TransactionKind::Batch,
            Self::Branches => event.kind == TransactionKind::BranchOperation,
        }
    }
}

/// The status column: committed revision, or the refusal's structural codes.
pub fn status_text(outcome: &TransactionOutcome) -> String {
    match outcome {
        TransactionOutcome::Committed { revision: Some(revision) } => format!("✓ r{revision}"),
        TransactionOutcome::Committed { revision: None } => "✓".into(),
        TransactionOutcome::Refused { report_code, domain_refusal_code, .. } => match domain_refusal_code {
            Some(domain) => format!("× {report_code} · {domain}"),
            None => format!("× {report_code}"),
        },
    }
}

/// The kind column of a non-exhaustive kind.
pub fn kind_text(kind: TransactionKind) -> &'static str {
    match kind {
        TransactionKind::Action => "Action",
        TransactionKind::Batch => "Batch",
        TransactionKind::BranchOperation => "Branch",
        _ => "Other",
    }
}

/// Every unit of work one transaction's ledger counted.
pub fn work_total(event: &TransactionEvent) -> u64 {
    let ledger = &event.work_ledger;
    ledger.invariant_evals_total()
        + ledger.managed_index_updates_total()
        + ledger.producer_evals_total()
        + ledger.reading_computes_total()
        + ledger.signal_node_evals_total()
}
