use worth_query_execution_attempt::facade::ports::AdmittedOperationExecutionPort as _;
use worth_query_installation::facade::ApplicationSchema;

use super::{
    approved_outcome, WorthQueryApplicationCommitDenial, WorthQueryApplicationCommitOutcome,
    WorthQueryApplicationIdempotencyBinding, WorthQueryApplicationIdempotencyResolution,
    WorthQueryElevationApprovalOutcome, WorthQueryRequestedElevation,
};
use crate::domain_computation::primary_graph::{
    WorthQueryAdmittedApplicationOperation, WorthQueryPrimaryGraphApplicationRuntime,
};
use worth_query_execution_runtime::facade::WorthQueryApplicationIdempotencyResolutionDenial;

impl<Schema: ApplicationSchema> WorthQueryPrimaryGraphApplicationRuntime<Schema> {
    /// Resolve an exact approval replay before current-state program materialization.
    ///
    /// An admission that holds no elevation approval binding has no approval replay: this
    /// returns `None` and the lane refuses it, typed, when it materializes.
    pub fn resolve_admitted_elevation_approval_replay<Operation, Input, Scope>(
        &self,
        phase: &worth_query_execution_runtime::facade::request_execution::WorthQueryAdvancementPhase<'_>,
        admission: &mut WorthQueryAdmittedApplicationOperation<Schema, Operation, Input, Scope>,
        idempotency: WorthQueryApplicationIdempotencyBinding,
    ) -> Result<
        Option<WorthQueryElevationApprovalOutcome>,
        (
            WorthQueryApplicationIdempotencyResolutionDenial,
            WorthQueryRequestedElevation,
        ),
    >
    where
        Input: Clone + Send + Sync + 'static,
    {
        if admission.elevation_approval_binding().is_none() {
            return Ok(None);
        }
        let resolution = self
            .resolve_admitted_application_idempotency(phase, admission, idempotency)
            .map_err(|denial| {
                let requested = admission
                    .take_elevation_approval_binding()
                    .expect("the elevation approval binding was checked above")
                    .into_requested();
                (denial, requested)
            })?
            .into_resolution();
        let outcome = match resolution {
            WorthQueryApplicationIdempotencyResolution::ReleasedOriginal(_) => WorthQueryApplicationCommitOutcome::Denied(crate::domain_computation::primary_graph::WorthQueryApplicationCommitDenial::original_effect_released()),
            WorthQueryApplicationIdempotencyResolution::Unseen => return Ok(None),
            WorthQueryApplicationIdempotencyResolution::RecoveredCommitted(receipt) => {
                WorthQueryApplicationCommitOutcome::RecoveredCommitted(receipt)
            }
            WorthQueryApplicationIdempotencyResolution::ProductUnpublished(owner) => {
                WorthQueryApplicationCommitOutcome::ProductUnpublished(owner)
            }
            WorthQueryApplicationIdempotencyResolution::ProductPreparationPending(owner) => {
                WorthQueryApplicationCommitOutcome::ProductPreparationPending(owner)
            }
            WorthQueryApplicationIdempotencyResolution::IntentDrift => {
                WorthQueryApplicationCommitOutcome::Denied(
                    WorthQueryApplicationCommitDenial::idempotency_intent_drift(),
                )
            }
        };
        let binding = admission
            .take_elevation_approval_binding()
            .expect("the elevation approval binding was checked above");
        Ok(Some(approved_outcome(outcome, binding)))
    }

    pub fn resolve_admitted_elevation_approval_replay_with_request<Operation, Input, Scope>(
        &self,
        execution: &worth_execution::ExecutionRequest<'_, '_>,
        admission: &mut WorthQueryAdmittedApplicationOperation<Schema, Operation, Input, Scope>,
        idempotency: WorthQueryApplicationIdempotencyBinding,
    ) -> Result<
        Option<WorthQueryElevationApprovalOutcome>,
        (
            WorthQueryApplicationIdempotencyResolutionDenial,
            WorthQueryRequestedElevation,
        ),
    >
    where
        Input: Clone + Send + Sync + 'static,
    {
        if admission.elevation_approval_binding().is_none() {
            return Ok(None);
        }
        let resolution = self
            .resolve_admitted_application_idempotency_with_request(
                execution,
                admission,
                idempotency,
            )
            .map_err(|denial| {
                let requested = admission
                    .take_elevation_approval_binding()
                    .expect("the elevation approval binding was checked above")
                    .into_requested();
                (denial, requested)
            })?
            .into_resolution();
        let outcome = match resolution {
            WorthQueryApplicationIdempotencyResolution::ReleasedOriginal(_) => WorthQueryApplicationCommitOutcome::Denied(crate::domain_computation::primary_graph::WorthQueryApplicationCommitDenial::original_effect_released()),
            WorthQueryApplicationIdempotencyResolution::Unseen => return Ok(None),
            WorthQueryApplicationIdempotencyResolution::RecoveredCommitted(receipt) => {
                WorthQueryApplicationCommitOutcome::RecoveredCommitted(receipt)
            }
            WorthQueryApplicationIdempotencyResolution::ProductUnpublished(owner) => {
                WorthQueryApplicationCommitOutcome::ProductUnpublished(owner)
            }
            WorthQueryApplicationIdempotencyResolution::ProductPreparationPending(owner) => {
                WorthQueryApplicationCommitOutcome::ProductPreparationPending(owner)
            }
            WorthQueryApplicationIdempotencyResolution::IntentDrift => {
                WorthQueryApplicationCommitOutcome::Denied(
                    WorthQueryApplicationCommitDenial::idempotency_intent_drift(),
                )
            }
        };
        let binding = admission
            .take_elevation_approval_binding()
            .expect("the elevation approval binding was checked above");
        Ok(Some(approved_outcome(outcome, binding)))
    }
}
