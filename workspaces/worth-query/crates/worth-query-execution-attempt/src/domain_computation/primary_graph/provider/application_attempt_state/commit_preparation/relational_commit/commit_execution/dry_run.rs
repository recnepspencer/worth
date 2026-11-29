//! Shared Query and Native preparation with no publication owner opened.
use super::{durable_custody::QueryNativeCustody, native_work, *};

pub(in crate::domain_computation::primary_graph::provider::application_attempt_state) fn prepare_and_discard(
    execution: worth_execution::ExecutionRequest<'_, '_>,
    provider: &WorthQueryPrimaryGraphProvider,
    prepared: WorthQueryPreparedApplicationCommit,
    allocation: worth_execution::ExecutionAllocationPolicy<'_, '_>,
) -> Result<
    worth_relational::facade::mvcc::DiscardedRelationalCommitCandidate,
    crate::domain_computation::WorthQueryProviderSessionCommitStop,
> {
    use crate::domain_computation::WorthQueryProviderSessionCommitStop as Stop;

    let mut query = native_work::prepare_before_native(&execution, provider, prepared)?;
    native_work::prepare_native_candidate(&execution, provider, &mut query)
        .map_err(|cause| native_work::memory_stop(cause, &query.attempt))?;
    native_work::prepare_candidate_support(&execution, provider, &mut query, allocation)
        .map_err(|cause| native_work::memory_stop(cause, &query.attempt))?;
    let QueryNativeCustody::Candidate(candidate) = query.native else {
        return Err(Stop::PreEffectDenied(failure(
            "Native preparation returned no candidate",
        )));
    };
    provider
        .graph
        .with_runtime(&execution, |runtime| {
            runtime.discard_prepared_candidate(candidate)
        })
        .map_err(transaction_commit_stop)
}
