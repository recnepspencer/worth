//! Refused writes, reported beside the settled head transitions to taps that
//! ask for them. A refusal moves no head, so it is never a
//! [`TransactionEvent`](super::TransactionEvent): it carries the codes that
//! name its cause, the head before and after the attempt, and the work the
//! attempt did. Never a message, row or input.
use std::time::Duration;

use super::{TransactionKind, TransactionTapRegistry, WorkLedgerSummary};
use crate::refusal_summary::WorthQueryRefusalCategory;
use crate::session::UndoHeadToken;

/// One write that settled without committing.
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct RefusedTransaction {
    /// This tap's own numbering of refusals, from 1, without gaps.
    pub seq: u64,
    /// The `seq` of the newest head transition this tap held before the
    /// refusal, `0` before any: where the refusal sits among them.
    pub after_seq: u64,
    pub kind: TransactionKind,
    /// The declared operation identity.
    pub operation_id: String,
    /// The branch the call acted on; empty when it could not be named.
    pub branch_name: String,
    /// The refusing owner's report code.
    pub report_code: String,
    pub category: Option<WorthQueryRefusalCategory>,
    /// The application rule's own code, such as `ledger.overdraft`.
    pub domain_refusal_code: Option<String>,
    /// The installed invariant that refused, when one did.
    pub rule: Option<String>,
    /// The branch head when the call began and when it settled.
    pub head_before: Option<UndoHeadToken>,
    pub head_after: Option<UndoHeadToken>,
    /// The work the refused attempt did before it stopped.
    pub work_ledger: WorkLedgerSummary,
    /// Monotonic time from the write's call to its refusal.
    pub duration: Duration,
}

impl RefusedTransaction {
    /// Whether both heads were observed and are the same exact head: nothing
    /// was committed on the branch while the call ran.
    pub fn head_unchanged(&self) -> bool {
        self.head_before.is_some() && self.head_before == self.head_after
    }
}

/// The structural cause of a refusal, as a write path classifies it.
pub(crate) struct RefusalFacts {
    pub report_code: String,
    pub category: Option<WorthQueryRefusalCategory>,
    pub domain_refusal_code: Option<String>,
    pub rule: Option<String>,
}

impl RefusalFacts {
    pub(crate) fn new(report_code: &str, category: Option<WorthQueryRefusalCategory>) -> Self {
        Self {
            report_code: report_code.to_owned(),
            category,
            domain_refusal_code: None,
            rule: None,
        }
    }
}

/// Where and how a refused write ran, as its observer saw it.
pub(crate) struct RefusedWrite {
    pub kind: TransactionKind,
    pub operation: &'static str,
    pub branch_name: String,
    pub head_before: Option<UndoHeadToken>,
    pub head_after: Option<UndoHeadToken>,
    pub work_ledger: WorkLedgerSummary,
    pub duration: Duration,
}

impl TransactionTapRegistry {
    /// The only projection of a refusal into a Home's taps.
    pub(crate) fn record_refusal(&self, write: RefusedWrite, facts: RefusalFacts) {
        self.publish_refusal(RefusedTransaction {
            seq: 0,
            after_seq: 0,
            kind: write.kind,
            operation_id: write.operation.to_owned(),
            branch_name: write.branch_name,
            report_code: facts.report_code,
            category: facts.category,
            domain_refusal_code: facts.domain_refusal_code,
            rule: facts.rule,
            head_before: write.head_before,
            head_after: write.head_after,
            work_ledger: write.work_ledger,
            duration: write.duration,
        });
    }
}
