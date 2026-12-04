//! Translates an ordinary idempotency read while preserving lifecycle custody.
#![deny(clippy::expect_used, clippy::unwrap_used, clippy::panic)]

use super::{
    WorthQueryApplicationCommitDenial, WorthQueryApplicationCommitOutcome,
    WorthQueryApplicationIdempotencyBinding, WorthQueryApplicationIdempotencyResolution,
};
use crate::domain_computation::primary_graph::{
    WorthQueryAdmittedApplicationOperation, WorthQueryPrimaryGraphApplicationRuntime,
};
use worth_query_execution_attempt::facade::primary_graph::application_attempt::governance_materialization::GovernanceLifecycleKind;
use worth_query_execution_runtime::facade::{
    request_execution::WorthQueryAdvancementPhase, WorthQueryApplicationIdempotencyResolutionDenial,
};
use worth_query_installation::facade::ApplicationSchema;

impl<Schema: ApplicationSchema> WorthQueryPrimaryGraphApplicationRuntime<Schema> {
    pub fn resolve_admitted_governance_replay<K: GovernanceLifecycleKind, O, I, E>(
        &self,
        phase: &WorthQueryAdvancementPhase<'_>,
        admission: &mut WorthQueryAdmittedApplicationOperation<Schema, O, I, E>,
        idempotency: WorthQueryApplicationIdempotencyBinding,
    ) -> Result<
        Option<K::Outcome>,
        (
            WorthQueryApplicationIdempotencyResolutionDenial,
            K::Predecessor,
        ),
    >
    where
        I: Clone + Send + Sync + 'static,
    {
        resolve_replay::<K, _, _, _, _>(admission, |admission| {
            self.resolve_admitted_application_idempotency(phase, admission, idempotency)
                .map(|read| read.into_resolution())
        })
    }

    pub(crate) fn resolve_admitted_governance_replay_with_request<
        K: GovernanceLifecycleKind,
        O,
        I,
        E,
    >(
        &self,
        execution: &worth_execution::ExecutionRequest<'_, '_>,
        admission: &mut WorthQueryAdmittedApplicationOperation<Schema, O, I, E>,
        idempotency: WorthQueryApplicationIdempotencyBinding,
    ) -> Result<
        Option<K::Outcome>,
        (
            WorthQueryApplicationIdempotencyResolutionDenial,
            K::Predecessor,
        ),
    >
    where
        I: Clone + Send + Sync + 'static,
    {
        resolve_replay::<K, _, _, _, _>(admission, |admission| {
            self.resolve_admitted_application_idempotency_with_request(
                execution,
                admission,
                idempotency,
            )
            .map(|read| read.into_resolution())
        })
    }
}

fn resolve_replay<K: GovernanceLifecycleKind, S, O, I, E>(
    admission: &mut WorthQueryAdmittedApplicationOperation<S, O, I, E>,
    read: impl FnOnce(
        &WorthQueryAdmittedApplicationOperation<S, O, I, E>,
    ) -> Result<
        WorthQueryApplicationIdempotencyResolution,
        WorthQueryApplicationIdempotencyResolutionDenial,
    >,
) -> Result<
    Option<K::Outcome>,
    (
        WorthQueryApplicationIdempotencyResolutionDenial,
        K::Predecessor,
    ),
> {
    if !K::has_replay_binding(admission) {
        return Ok(None);
    }
    let result = read(admission).map(replay_outcome).transpose();
    match result {
        None => Ok(None),
        // The read can only observe admission, so a matching binding remains
        // available on every terminal that transfers custody.
        Some(result) => K::take_binding(admission).map_or(Ok(None), |binding| match result {
            Ok(outcome) => Ok(Some(K::outcome(outcome, binding))),
            Err(denial) => Err((denial, K::replay_predecessor(binding))),
        }),
    }
}

fn replay_outcome(
    resolution: WorthQueryApplicationIdempotencyResolution,
) -> Option<WorthQueryApplicationCommitOutcome> {
    use WorthQueryApplicationCommitOutcome as Outcome;
    use WorthQueryApplicationIdempotencyResolution as Resolution;
    Some(match resolution {
        Resolution::Unseen => return None,
        Resolution::ReleasedOriginal(_) => {
            Outcome::Denied(WorthQueryApplicationCommitDenial::original_effect_released())
        }
        Resolution::RecoveredCommitted(receipt) => Outcome::RecoveredCommitted(receipt),
        Resolution::ProductUnpublished(owner) => Outcome::ProductUnpublished(owner),
        Resolution::ProductPreparationPending(owner) => Outcome::ProductPreparationPending(owner),
        Resolution::IntentDrift => {
            Outcome::Denied(WorthQueryApplicationCommitDenial::idempotency_intent_drift())
        }
    })
}
