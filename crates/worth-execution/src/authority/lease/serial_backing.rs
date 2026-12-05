//! An owned, policy-bounded lease backing that has no physical pool.
use super::{ExecutionAuthority, ExecutionResourceLease, LeaseDenial, LeaseRequest};
use std::num::NonZeroUsize;
use worth_foundational::{
    DeterminismContract, ExecutionBudget, ExecutionPosture, ExecutionRequestPolicy,
};

impl ExecutionResourceLease<'static> {
    /// Grants a serial request the same checked execution doors as a physical
    /// lease. The backing owns no pool and never constructs a thread.
    /// Children share its ledger and inherit its posture, interruption and limits.
    /// An equivalence contract needs a physical authority's installed registry.
    pub fn serial(request: LeaseRequest) -> Result<Self, LeaseDenial> {
        Self::on_inline_authority(ExecutionAuthority::serial(), request)
    }

    /// Funds a self-contained operation with its own inline ledger. A
    /// reservation stays with this operation and its descendants. Callers
    /// coordinating transfers with other requests use a shared authority.
    pub fn independent_serial(request: LeaseRequest) -> Result<Self, LeaseDenial> {
        Self::on_inline_authority(&ExecutionAuthority::inline_serial(), request)
    }

    fn on_inline_authority(
        authority: &ExecutionAuthority,
        request: LeaseRequest,
    ) -> Result<Self, LeaseDenial> {
        if !matches!(
            request.policy.determinism(),
            DeterminismContract::CanonicalBitwise
        ) {
            return Err(LeaseDenial::refused(
                LeaseDenial::EquivalenceContractUnavailable,
            ));
        }
        let policy = match request.policy.accounting() {
            Some(budget) => ExecutionRequestPolicy::new(
                ExecutionPosture::Serial,
                request.policy.determinism(),
                ExecutionBudget::new(
                    NonZeroUsize::MIN,
                    budget.charged_memory_bytes(),
                    budget.work_ceiling(),
                ),
            ),
            None => ExecutionRequestPolicy::for_workers(
                ExecutionPosture::Serial,
                request.policy.determinism(),
                NonZeroUsize::MIN,
            ),
        };
        authority
            .request_lease(LeaseRequest {
                policy,
                cancellation: request.cancellation,
                deadline: request.deadline,
            })
            .map(|lease| lease.into_owned())
    }
}

#[cfg(test)]
mod tests;
