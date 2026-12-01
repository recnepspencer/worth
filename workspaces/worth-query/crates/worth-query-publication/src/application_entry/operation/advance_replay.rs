//! Fresh operation advancement and receipt-bound replay for both output shapes.
use super::*;
use worth_query_declaration::facade::application_program::ApplicationActionDeclaration;
use worth_query_execution::facade::domain_computation::WorthQueryProductUnpublishedRecovery;
use worth_query_execution::facade::primary_graph::{
    WorthQueryAdmittedIdempotencyRead, WorthQueryApplicationIdempotencyResolution as Resolution,
    WorthQueryManagedApplicationRecoveryDenial as RecoveryDenial,
    WorthQueryManagedApplicationRecoveryOutcome as Recovery,
    WorthQueryManagedApplicationRecoveryPerformed, WorthQueryOutputSourceReplay,
    WorthQueryRecoveredApplicationCommitReceipt,
};
use WorthQueryOperationAdvance as Advance;
use WorthQueryOperationAdvanceDenial as Denial;

pub(super) fn advance<S, I, P, O, Settled, Terminal>(
    operation: O,
    request: &WorthQueryApplicationRequest<'_, '_, '_, S>,
    describe: impl FnOnce(
        &O,
    ) -> (
        &WorthQueryProgramApplicationRuntime<S, P>,
        &WorthQueryOperationDescription<S, I>,
    ),
    run: impl FnOnce(
        O,
        &WorthQueryAdvancementPhase<'_>,
        &WorthQueryApplicationRequest<'_, '_, '_, S>,
    ) -> Advance<O, Settled, Terminal>,
) -> Advance<O, Settled, Terminal>
where
    S: ApplicationSchema,
    I: ApplicationMutationIntent<S>,
    P: ApplicationProgramDefinition<S>,
{
    let (runtime, description) = describe(&operation);
    if let Some(original) = &description.original
        && let Err(cause) = request.application.admit_original_operation_owner(
            &original.owner,
            &worth_query_execution::publication_boundary::program_publication_access(),
        )
    {
        return Advance::Refused {
            operation,
            denial: Denial::Original(cause),
        };
    }
    if !std::ptr::eq(runtime.runtime(), request.application) || description.branch != request.branch
    {
        return Advance::Refused {
            operation,
            denial: Denial::FreshRequestMismatch,
        };
    }
    let runtime = request.application;
    let mut retained = Some(operation);
    match runtime.with_application_advancement(request.scope, |phase| {
        run(
            retained
                .take()
                .expect("one admitted advance owns its operation"),
            &phase,
            request,
        )
    }) {
        Ok(outcome) => outcome,
        Err(cause) => Advance::Refused {
            operation: retained.expect("refused opening retains the operation"),
            denial: Denial::Execution(cause),
        },
    }
}

pub(super) fn require_replay_receipt(
    read: WorthQueryAdmittedIdempotencyRead,
    original: &WorthQueryOutputSourceReplay<'_>,
) -> Result<(), WorthQueryApplicationRecoveryRequestDenial> {
    let receipt = match read.into_resolution() {
        Resolution::RecoveredCommitted(receipt) => receipt,
        Resolution::ReleasedOriginal(original) => {
            return Err(WorthQueryApplicationRecoveryRequestDenial::ReleasedOriginal(original));
        }
        Resolution::ProductUnpublished(_)
        | Resolution::ProductPreparationPending(_)
        | Resolution::IntentDrift
        | Resolution::Unseen => {
            return Err(WorthQueryApplicationRecoveryRequestDenial::Recovery(
                RecoveryDenial::BindingMismatch,
            ));
        }
    };
    if !original.matches_recorded(&receipt) {
        return Err(WorthQueryApplicationRecoveryRequestDenial::Recovery(
            RecoveryDenial::BindingMismatch,
        ));
    }
    Ok(())
}

pub(super) fn admit_advance_action<S, I, P>(
    phase: &WorthQueryAdvancementPhase<'_>,
    request: &WorthQueryApplicationRequest<'_, '_, '_, S>,
    runtime: &WorthQueryProgramApplicationRuntime<S, P>,
    action: &ApplicationActionDeclaration,
) -> Result<(), Denial>
where
    S: ApplicationSchema,
    I: ApplicationMutationIntent<S>,
    P: ApplicationProgramDefinition<S>,
{
    let selected = request
        .application
        .on_branch(request.branch)
        .select(phase)
        .map_err(Denial::Observation)?;
    let owner = runtime
        .selected_program_owner(&selected)
        .map_err(Denial::Program)?;
    owner
        .resolve_declared_action::<I::Binding>(action)
        .map_err(Denial::Action)?;
    Ok(())
}

pub(super) enum OriginalReplay {
    Pending,
    Unseen,
    Committed(WorthQueryRecoveredApplicationCommitReceipt),
}

pub(super) fn readmit_original(
    retained: &mut Option<WorthQueryProductUnpublishedRecovery>,
    recovered: &mut Option<WorthQueryManagedApplicationRecoveryPerformed>,
    cleanup: &mut WorthQueryOperationCleanup,
    read: impl FnOnce() -> Result<
        WorthQueryAdmittedIdempotencyRead,
        WorthQueryApplicationRecoveryRequestDenial,
    >,
    recover: impl FnOnce(&WorthQueryProductUnpublishedRecovery) -> Result<Recovery, RecoveryDenial>,
) -> Result<OriginalReplay, Denial> {
    if retained.is_none() {
        match read().map_err(Denial::Recovery)?.into_resolution() {
            Resolution::ProductUnpublished(partial) => *retained = Some(partial.into_recovery()),
            Resolution::RecoveredCommitted(receipt) => {
                let access =
                    worth_query_execution::publication_boundary::program_publication_access();
                if recovered
                    .as_ref()
                    .is_some_and(|performed| !performed.matches_original_receipt(&access, &receipt))
                {
                    return Err(Denial::RecoveryCarrierUnavailable);
                }
                return Ok(OriginalReplay::Committed(receipt));
            }
            Resolution::Unseen => return Ok(OriginalReplay::Unseen),
            Resolution::ReleasedOriginal(original) => {
                return Err(Denial::Recovery(
                    WorthQueryApplicationRecoveryRequestDenial::ReleasedOriginal(original),
                ));
            }
            Resolution::IntentDrift | Resolution::ProductPreparationPending(_) => {
                return Err(Denial::RecoveryCarrierUnavailable);
            }
        }
    }
    let native = retained.as_ref().expect("actual native partial retained");
    match recover(native).map_err(|cause| {
        Denial::Recovery(WorthQueryApplicationRecoveryRequestDenial::Recovery(cause))
    })? {
        Recovery::Performed(performed) => {
            *retained = None;
            *recovered = Some(performed);
        }
        Recovery::ProductUnpublished {
            next,
            prior_cleanup_failure,
        } => {
            cleanup.absorb_release_failure(prior_cleanup_failure);
            *retained = Some(next);
        }
        Recovery::NoEffect => return Err(original_unavailable()),
    }
    Ok(OriginalReplay::Pending)
}

fn original_unavailable() -> Denial {
    Denial::Original(worth_query_execution::publication_boundary::original_operation::WorthQueryOriginalOperationDenial::OwnershipMaterialUnavailable)
}
