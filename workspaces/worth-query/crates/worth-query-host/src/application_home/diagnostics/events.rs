//! What a transaction tap reports: declared identities, structural codes and
//! counts. No event carries a row, a key, an input or a refusal message.

use std::collections::BTreeMap;
use std::time::Duration;

use worth_execution::{ReadWork, WorkLedgerEvent as Work, WorkLedgerSnapshot};

use super::RefusedTransaction;
use crate::session::UndoHeadToken;

/// The most events one tap keeps undrained.
pub const MAX_TAP_CAPACITY: usize = 4096;

/// How many undrained events a tap keeps before dropping its oldest.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct TransactionTapConfig {
    capacity: usize,
    refusals: bool,
}

impl TransactionTapConfig {
    /// A tap keeping up to `capacity` events, `1..=MAX_TAP_CAPACITY`.
    pub const fn bounded(capacity: usize) -> Result<Self, DiagnosticsDenial> {
        if capacity == 0 || capacity > MAX_TAP_CAPACITY {
            return Err(DiagnosticsDenial::CapacityOutOfRange {
                requested: capacity,
            });
        }
        Ok(Self {
            capacity,
            refusals: false,
        })
    }

    /// Also keep every refused action, batch, workflow and writeback, up to
    /// the same capacity, in [`TransactionEventBatch::refusals`]. Writes
    /// classify and observe their refusals only while such a tap is open.
    pub const fn with_refusals(mut self) -> Self {
        self.refusals = true;
        self
    }

    pub const fn capacity(self) -> usize {
        self.capacity
    }

    /// Whether the tap keeps refused writes.
    pub const fn reports_refusals(self) -> bool {
        self.refusals
    }
}

/// Why a transaction tap could not start.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum DiagnosticsDenial {
    /// The Home closed; nothing more can commit to it.
    HomeClosed,
    /// The operating system refused the notifier thread; nothing registered.
    NotifierUnavailable,
    /// The capacity was zero or above [`MAX_TAP_CAPACITY`].
    CapacityOutOfRange { requested: usize },
}

/// The events a tap held after the drained sequence number.
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct TransactionEventBatch {
    pub events: Vec<TransactionEvent>,
    /// Every held refusal, oldest first, when the tap keeps them.
    pub refusals: Vec<RefusedTransaction>,
    /// Events this tap dropped, since it opened, to stay within capacity.
    pub dropped_total: u64,
    /// Refusals this tap dropped, since it opened, to stay within capacity.
    pub refusals_dropped_total: u64,
    /// The sequence number of the tap's newest event, `0` before any.
    pub latest_seq: u64,
}

/// One settled head transition and the work it caused.
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct TransactionEvent {
    /// This tap's own numbering, from 1, without gaps.
    pub seq: u64,
    pub kind: TransactionKind,
    /// The declared operation identity, or the branch operation's code.
    pub operation_id: String,
    /// The branch the call acted on; empty when it could not be named.
    pub branch_name: String,
    pub outcome: TransactionOutcome,
    /// The exact head reached by this transition.
    pub resulting_head: Option<UndoHeadToken>,
    pub changed_record_count: u64,
    pub emitted_effect_count: u64,
    /// The declared correlation family of a committed external effect.
    pub aftermath_correlation_family: Option<String>,
    pub work_ledger: WorkLedgerSummary,
    /// Monotonic time from the write's call to its settled commit; none for
    /// a branch operation or an adopted preview.
    pub duration: Option<Duration>,
}

/// The host call a [`TransactionEvent`] reports.
#[non_exhaustive]
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum TransactionKind {
    /// `run`, `run_with_key`, `run_governed` or `run_governed_with_key`.
    Action,
    /// A session batch's commit.
    Batch,
    /// A workflow birth or operation.
    Workflow,
    /// A Bridge truth writeback.
    Writeback,
    /// A branch catalog operation.
    BranchOperation,
}

/// The published revision of the settled transition.
#[derive(Clone, Debug, Eq, PartialEq)]
pub enum TransactionOutcome {
    Committed { revision: Option<u64> },
}

/// Evaluations and logical graph reads caused by one call.
#[derive(Clone, Debug, Default, Eq, PartialEq)]
pub struct WorkLedgerSummary {
    pub read_work: ReadWork,
    pub invariant_evals: BTreeMap<String, u64>,
    pub managed_index_updates: BTreeMap<String, u64>,
    pub producer_evals: BTreeMap<String, u64>,
    pub producer_early_cutoffs: BTreeMap<String, u64>,
    pub reading_computes: BTreeMap<String, u64>,
    pub reading_cache_hits: BTreeMap<String, u64>,
    /// By `(stage, node)`; a node outside any stage has no stage.
    pub signal_node_evals: BTreeMap<(Option<String>, String), u64>,
    pub signal_branch_recomputed: BTreeMap<String, u64>,
    pub signal_branch_shared: BTreeMap<String, u64>,
    /// Authorization paths evaluated, by evaluating owner.
    pub authorization_paths_evaluated: BTreeMap<String, u64>,
    /// Adjacency edges authorization evaluations inspected, by owner.
    pub authorization_edges_inspected: BTreeMap<String, u64>,
    /// Authorization currentness verdicts reused for an unchanged snapshot.
    pub authorization_verdicts_reused: BTreeMap<String, u64>,
    /// Maintained reachability-closure entries authorization reads looked up.
    pub authorization_index_entries_read: BTreeMap<String, u64>,
    /// Authorization steps that fell back from an over-budget closure to a
    /// live walk.
    pub authorization_index_fallbacks: BTreeMap<String, u64>,
}

impl WorkLedgerSummary {
    pub(crate) fn of(ledger: &WorkLedgerSnapshot) -> Self {
        let mut summary = Self {
            read_work: ledger.read_work(),
            ..Self::default()
        };
        for (event, identity, count) in ledger.entries() {
            let counts = match event {
                Work::InvariantEvaluated => &mut summary.invariant_evals,
                Work::ManagedIndexUpdated => &mut summary.managed_index_updates,
                Work::ProducerEvaluated => &mut summary.producer_evals,
                Work::ProducerCutOff => &mut summary.producer_early_cutoffs,
                Work::ReadingComputed => &mut summary.reading_computes,
                Work::ReadingCacheHit => &mut summary.reading_cache_hits,
                Work::SignalBranchNodeRecomputed => &mut summary.signal_branch_recomputed,
                Work::SignalBranchNodeShared => &mut summary.signal_branch_shared,
                Work::AuthorizationPathEvaluated => &mut summary.authorization_paths_evaluated,
                Work::AuthorizationEdgeInspected => &mut summary.authorization_edges_inspected,
                Work::AuthorizationVerdictReused => &mut summary.authorization_verdicts_reused,
                Work::AuthorizationIndexEntryRead => &mut summary.authorization_index_entries_read,
                Work::AuthorizationIndexFallback => &mut summary.authorization_index_fallbacks,
                Work::SignalNodeEvaluated => {
                    let node = match identity.split_once('\u{1f}') {
                        Some((stage, node)) => (Some(stage.to_owned()), node.to_owned()),
                        None => (None, identity.to_owned()),
                    };
                    summary.signal_node_evals.insert(node, count);
                    continue;
                }
            };
            counts.insert(identity.to_owned(), count);
        }
        summary
    }

    pub fn invariant_evals_total(&self) -> u64 {
        self.invariant_evals.values().sum()
    }

    pub fn managed_index_updates_total(&self) -> u64 {
        self.managed_index_updates.values().sum()
    }

    pub fn producer_evals_total(&self) -> u64 {
        self.producer_evals.values().sum()
    }

    pub fn producer_early_cutoffs_total(&self) -> u64 {
        self.producer_early_cutoffs.values().sum()
    }

    pub fn reading_computes_total(&self) -> u64 {
        self.reading_computes.values().sum()
    }

    pub fn reading_cache_hits_total(&self) -> u64 {
        self.reading_cache_hits.values().sum()
    }

    pub fn signal_node_evals_total(&self) -> u64 {
        self.signal_node_evals.values().sum()
    }
}

worth_query_admission::query_denial_report!(
    DiagnosticsDenial, "query.host.diagnostics.tap", "The transaction tap could not be opened.",
    match {
        Self::HomeClosed => (NotFound),
        Self::NotifierUnavailable => (Unavailable, Retry(RetryHint::AfterBackoff)),
        Self::CapacityOutOfRange { .. } => (InvalidInput),
    }
);

use worth_execution::report::{Disposition::Retry, RetryHint};
