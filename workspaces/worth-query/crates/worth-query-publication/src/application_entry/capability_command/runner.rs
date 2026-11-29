//! Routes an authorized native command through its keyed execution or recovery.
use super::*;
use worth_query_execution::facade::primary_graph::{
    WorthQueryAdmittedApplicationOperation, WorthQueryApplicationIdempotencyBinding,
    WorthQueryApplicationIdempotencyResolution, WorthQueryApplicationIdempotencyResolutionDenial,
    WorthQueryManagedApplicationRecoveryDenial,
};
use worth_query_execution::publication_boundary::program_publication_access;

pub(super) enum CapabilityCommandStop {
    Recovery(WorthQueryManagedApplicationRecoveryDenial),
    Idempotency(WorthQueryApplicationIdempotencyResolutionDenial),
    IntentDrift,
}

pub(super) fn run_capability_command<
    S: ApplicationSchema,
    O,
    I: Clone + Send + Sync + 'static,
    Scope,
    D,
>(
    phase: &WorthQueryAdvancementPhase<'_>,
    request: &WorthQueryApplicationRequest<'_, '_, '_, S>,
    admission: WorthQueryAdmittedApplicationOperation<S, O, I, Scope>,
    idempotency: WorthQueryApplicationIdempotencyBinding,
    action: NativeCommandAction<'_>,
    stop: impl Fn(CapabilityCommandStop) -> D,
    commit: impl FnOnce(
        WorthQueryAdmittedApplicationOperation<S, O, I, Scope>,
    ) -> Result<WorthQueryApplicationCommitOutcome, D>,
) -> Result<NativeCommandResult, D> {
    use CapabilityCommandStop as Denial;
    let publication = program_publication_access();
    let read = if let NativeCommandAction::Recover(recovery) = action {
        return request
            .application
            .recover_admitted_unpublished_source_operation(
                phase,
                &publication,
                recovery,
                &admission,
                idempotency,
            )
            .map(NativeCommandResult::Recovered)
            .map_err(|cause| stop(Denial::Recovery(cause)));
    } else {
        request
            .application
            .resolve_admitted_application_idempotency(phase, &admission, idempotency)
            .map_err(Denial::Idempotency)
    };
    let read = read.map_err(&stop)?;
    if !matches!(action, NativeCommandAction::Execute) {
        return Ok(NativeCommandResult::Resolved(read));
    }
    use WorthQueryApplicationIdempotencyResolution as Resolution;
    let outcome = match read.into_resolution() {
        Resolution::ProductUnpublished(effects) => {
            WorthQueryApplicationCommitOutcome::ProductUnpublished(effects)
        }
        Resolution::ProductPreparationPending(pending) => {
            WorthQueryApplicationCommitOutcome::ProductPreparationPending(pending)
        }
        Resolution::RecoveredCommitted(receipt) => {
            WorthQueryApplicationCommitOutcome::RecoveredCommitted(receipt)
        }
        Resolution::IntentDrift => return Err(stop(Denial::IntentDrift)),
        Resolution::ReleasedOriginal(_) => {
            return Err(stop(Denial::Idempotency(
                WorthQueryApplicationIdempotencyResolutionDenial::original_effect_released(),
            )))
        }
        Resolution::Unseen => commit(admission)?,
    };
    Ok(NativeCommandResult::Commit(outcome))
}
