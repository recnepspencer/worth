//! Typed settlement of a Session mutation.

use worth_query_execution::facade::primary_graph::{
    WorthQueryApplicationCommitReceipt, WorthQueryApplicationUncommitted,
    WorthQueryRecoveredApplicationCommitReceipt,
};
use worth_query_publication::facade::application_entry::WorthQueryApplicationRequestMutationDenial;

/// A committed mutation result paired with its live commit receipt.
#[derive(Debug)]
pub struct WorthQuerySessionCommit<ResultValue> {
    pub(in crate::session) receipt: WorthQueryApplicationCommitReceipt,
    pub(in crate::session) result: ResultValue,
}

impl<ResultValue> WorthQuerySessionCommit<ResultValue> {
    pub const fn receipt(&self) -> &WorthQueryApplicationCommitReceipt {
        &self.receipt
    }

    /// Exact composite revision committed by this mutation.
    pub fn revision(&self) -> &worth_runtime_world::facade::CompositeCommitIdentity {
        self.receipt
            .committed_product_publication()
            .composite_commit()
    }

    pub const fn result(&self) -> &ResultValue {
        &self.result
    }

    pub fn into_result(self) -> ResultValue {
        self.result
    }

    pub fn into_parts(self) -> (WorthQueryApplicationCommitReceipt, ResultValue) {
        (self.receipt, self.result)
    }
}

/// Every non-fresh-commit outcome from [`WorthQueryHostSession::run`] and
/// [`WorthQueryHostSession::run_with_key`] or [`WorthQueryHostSession::run_with_key_at_head`],
/// preserving typed denials and
/// uncommitted recovery custody without hiding any case.
#[derive(Debug)]
pub enum WorthQuerySessionRunDenial<DomainDenial> {
    Request(Box<WorthQueryApplicationRequestMutationDenial>),
    DomainDenied(Box<DomainDenial>),
    AlreadyCommitted(Box<WorthQueryApplicationCommitReceipt>),
    RecoveredCommitted(WorthQueryRecoveredApplicationCommitReceipt),
    IdempotencyIntentDrift,
    /// A fresh caller-keyed mutation required a different branch head.
    HeadMoved,
    /// All bounded deterministic auto-idempotency probe slots were already occupied.
    AutoIdempotencyKeysExhausted,
    Cancelled,
    DeadlineExceeded,
    Uncommitted(Box<WorthQueryApplicationUncommitted>),
}

impl<DomainDenial> From<WorthQueryApplicationRequestMutationDenial>
    for WorthQuerySessionRunDenial<DomainDenial>
{
    fn from(cause: WorthQueryApplicationRequestMutationDenial) -> Self {
        Self::Request(Box::new(cause))
    }
}

#[cfg(test)]
mod tests {
    use super::WorthQuerySessionRunDenial;

    #[test]
    fn run_denial_fits_in_a_small_result_even_with_a_large_domain_denial() {
        assert!(std::mem::size_of::<WorthQuerySessionRunDenial<[u8; 4096]>>() <= 128);
    }
}
