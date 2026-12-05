//! The Transaction Waterfall: what the Home's transaction tap reported while
//! the session could read the whole product, head transitions and refused
//! writes in the order they settled. Withholding clears it.
use std::collections::{BTreeMap, VecDeque};
use std::time::Duration;

use worth_query_host::facade::diagnostics::{
    RefusedTransaction, TransactionEvent, TransactionKind, TransactionOutcome, TransactionTapGuard,
    WorkLedgerSummary,
};

use super::ledger::{authorization_work, AuthorizationWork};

/// The newest transactions, and separately the newest refusals, the waterfall keeps.
pub const WATERFALL_CAPACITY: usize = 512;

/// One waterfall row's identity: a head transition's or a refusal's own `seq`.
#[derive(Clone, Copy, Debug, Eq, Hash, Ord, PartialEq, PartialOrd)]
pub enum TransactionRow {
    Committed(u64),
    Refused(u64),
}

/// One waterfall row.
#[derive(Clone, Copy, Debug)]
pub enum WaterfallEntry<'a> {
    Committed(&'a TransactionEvent),
    Refused(&'a RefusedTransaction),
}

impl<'a> WaterfallEntry<'a> {
    pub fn row(self) -> TransactionRow {
        match self {
            Self::Committed(event) => TransactionRow::Committed(event.seq),
            Self::Refused(refused) => TransactionRow::Refused(refused.seq),
        }
    }

    pub fn is_refused(self) -> bool {
        matches!(self, Self::Refused(_))
    }

    pub fn kind(self) -> TransactionKind {
        match self {
            Self::Committed(event) => event.kind,
            Self::Refused(refused) => refused.kind,
        }
    }

    pub fn operation_id(self) -> &'a str {
        match self {
            Self::Committed(event) => &event.operation_id,
            Self::Refused(refused) => &refused.operation_id,
        }
    }

    pub fn branch_name(self) -> &'a str {
        match self {
            Self::Committed(event) => &event.branch_name,
            Self::Refused(refused) => &refused.branch_name,
        }
    }

    pub fn work_ledger(self) -> &'a WorkLedgerSummary {
        match self {
            Self::Committed(event) => &event.work_ledger,
            Self::Refused(refused) => &refused.work_ledger,
        }
    }

    /// Monotonic time from the call to its commit or refusal; none for a
    /// branch operation or an adopted preview.
    pub fn duration(self) -> Option<Duration> {
        match self {
            Self::Committed(event) => event.duration,
            Self::Refused(refused) => Some(refused.duration),
        }
    }

    /// The `#seq` column: a refusal is numbered after the commit it follows.
    pub fn label(self) -> String {
        match self {
            Self::Committed(event) => format!("#{}", event.seq),
            Self::Refused(refused) => format!("#{}×{}", refused.after_seq, refused.seq),
        }
    }

    /// The status column: committed revision, or the refusal's codes.
    pub fn status_text(self) -> String {
        match self {
            Self::Committed(event) => status_text(&event.outcome),
            Self::Refused(refused) => refusal_text(refused),
        }
    }

    /// Where the row sits: a refusal right after the commit it follows.
    fn order(self) -> (u64, bool, u64) {
        match self {
            Self::Committed(event) => (event.seq, false, 0),
            Self::Refused(refused) => (refused.after_seq, true, refused.seq),
        }
    }
}

#[derive(Clone, Debug, Default)]
pub struct Waterfall {
    events: VecDeque<TransactionEvent>,
    refusals: VecDeque<RefusedTransaction>,
    latest_seq: u64,
    dropped_total: u64,
    refusals_dropped_total: u64,
    withheld: bool,
}

impl Waterfall {
    /// Kept head transitions, oldest first.
    pub fn events(&self) -> impl DoubleEndedIterator<Item = &TransactionEvent> {
        self.events.iter()
    }

    /// Kept refused writes, oldest first.
    pub fn refusals(&self) -> impl DoubleEndedIterator<Item = &RefusedTransaction> {
        self.refusals.iter()
    }

    /// Kept rows, committed and refused.
    pub fn len(&self) -> usize {
        self.events.len() + self.refusals.len()
    }

    pub fn is_empty(&self) -> bool {
        self.len() == 0
    }

    /// The session lacked whole-product read authority at the last refresh.
    pub fn is_withheld(&self) -> bool {
        self.withheld
    }

    /// Rows the tap's rings overwrote before they were read.
    pub fn dropped_total(&self) -> u64 {
        self.dropped_total + self.refusals_dropped_total
    }

    /// Highest transaction sequence drained so far; stays monotonic across [`Self::clear`].
    pub fn latest_seq(&self) -> u64 {
        self.latest_seq
    }

    /// Clears displayed rows while keeping `latest_seq` monotonic so old events do not replay.
    pub fn clear(&mut self) {
        self.events.clear();
        self.refusals.clear();
    }

    /// Kept rows `filter` admits, newest first.
    pub fn filtered(&self, filter: TransactionFilter) -> Vec<WaterfallEntry<'_>> {
        let committed = self.events.iter().map(WaterfallEntry::Committed);
        let refused = self.refusals.iter().map(WaterfallEntry::Refused);
        let mut rows: Vec<_> = committed.chain(refused).filter(|row| filter.admits(*row)).collect();
        rows.sort_by_key(|row| std::cmp::Reverse(row.order()));
        rows
    }

    pub fn event(&self, seq: u64) -> Option<&TransactionEvent> {
        self.events.iter().find(|event| event.seq == seq)
    }

    pub fn refusal(&self, seq: u64) -> Option<&RefusedTransaction> {
        self.refusals.iter().find(|refused| refused.seq == seq)
    }

    pub fn entry(&self, row: TransactionRow) -> Option<WaterfallEntry<'_>> {
        match row {
            TransactionRow::Committed(seq) => self.event(seq).map(WaterfallEntry::Committed),
            TransactionRow::Refused(seq) => self.refusal(seq).map(WaterfallEntry::Refused),
        }
    }

    /// Managed-index updates across every kept commit, by declared index.
    pub fn index_updates(&self) -> BTreeMap<String, u64> {
        let mut totals = BTreeMap::new();
        for event in &self.events {
            for (index, count) in &event.work_ledger.managed_index_updates {
                *totals.entry(index.clone()).or_insert(0) += count;
            }
        }
        totals
    }

    /// Authorization work across every kept row, by evaluating owner.
    pub fn authorization_work(&self) -> Vec<AuthorizationWork> {
        let committed = self.events.iter().map(|event| &event.work_ledger);
        authorization_work(committed.chain(self.refusals.iter().map(|refused| &refused.work_ledger)))
    }

    pub(crate) fn drain(&mut self, tap: &TransactionTapGuard) {
        let batch = tap.drain_since(self.latest_seq);
        self.withheld = false;
        self.latest_seq = self.latest_seq.max(batch.latest_seq);
        self.dropped_total = batch.dropped_total;
        self.refusals_dropped_total = batch.refusals_dropped_total;
        self.events.extend(batch.events);
        self.refusals.extend(batch.refusals);
        while self.events.len() > WATERFALL_CAPACITY {
            self.events.pop_front();
        }
        while self.refusals.len() > WATERFALL_CAPACITY {
            self.refusals.pop_front();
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

    pub fn admits(self, row: WaterfallEntry<'_>) -> bool {
        match self {
            Self::All => true,
            Self::Committed => !row.is_refused(),
            Self::Refused => row.is_refused(),
            Self::Actions => row.kind() == TransactionKind::Action,
            Self::Batches => row.kind() == TransactionKind::Batch,
            Self::Branches => row.kind() == TransactionKind::BranchOperation,
        }
    }
}

/// A committed status: its revision.
pub fn status_text(outcome: &TransactionOutcome) -> String {
    match outcome {
        TransactionOutcome::Committed { revision: Some(revision) } => format!("✓ r{revision}"),
        TransactionOutcome::Committed { revision: None } => "✓".into(),
    }
}

/// A refused status: the domain code when the rule named one, else the
/// refusing owner's report code.
pub fn refusal_text(refused: &RefusedTransaction) -> String {
    let code = refused.domain_refusal_code.as_deref().unwrap_or(&refused.report_code);
    match refused.category {
        Some(category) => format!("× {category:?} · {code}"),
        None => format!("× {code}"),
    }
}

/// The kind column of a non-exhaustive kind.
pub fn kind_text(kind: TransactionKind) -> &'static str {
    match kind {
        TransactionKind::Action => "Action",
        TransactionKind::Batch => "Batch",
        TransactionKind::Workflow => "Workflow",
        TransactionKind::Writeback => "Writeback",
        TransactionKind::BranchOperation => "Branch",
        _ => "Other",
    }
}

/// The timing column: microseconds below a millisecond, else milliseconds.
pub fn duration_text(duration: Option<Duration>) -> String {
    match duration {
        None => "—".into(),
        Some(d) if d < Duration::from_millis(1) => format!("{} µs", d.as_micros()),
        Some(d) => format!("{:.1} ms", d.as_secs_f64() * 1000.),
    }
}

/// Every unit of work one row's ledger counted.
pub fn work_total(ledger: &WorkLedgerSummary) -> u64 {
    ledger.invariant_evals_total()
        + ledger.managed_index_updates_total()
        + ledger.producer_evals_total()
        + ledger.reading_computes_total()
        + ledger.signal_node_evals_total()
}
