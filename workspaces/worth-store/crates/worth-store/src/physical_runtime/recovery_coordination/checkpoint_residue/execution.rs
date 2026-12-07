use worth_proof::TransitionOutcome;
use worth_store_physical_backend::{
    execute_recovery_cleanup_removal, AdmittedRecoveryFilesystemMedia,
    BackendRecoveryCleanupRemovalOutcome, MediaOperationRole,
};
use worth_store_physical_format::PhysicalCheckpointIdentity;

use crate::physical_runtime::recovery_coordination::settlement::{completion_posture, settle};
use crate::physical_runtime::work::{
    CompletedPhysicalCheckpointAction, IndeterminatePhysicalCheckpointAction,
    PhysicalCheckpointRecoveryAction, PhysicalCheckpointWorkAction, PhysicalCheckpointWorkScope,
    PhysicalEffectRecoveryObligation, PhysicalExecutorDispatch, PhysicalExecutorOutcome,
    PhysicalMutationWorkRequest,
};
use crate::physical_runtime::{
    PhysicalBackgroundFamily, PhysicalDispatchRoute, PhysicalWorkAdmission,
    PhysicalWorkCompletionPosture,
};

use super::{
    AdmittedCheckpointResidue, PhysicalRecoveryCoordination, RecoveryCheckpointResidueDenial,
    RecoveryCheckpointResidueOutcome,
};

pub(super) fn remove(
    coordination: &PhysicalRecoveryCoordination,
    media: &AdmittedRecoveryFilesystemMedia,
    admitted: AdmittedCheckpointResidue,
) -> RecoveryCheckpointResidueOutcome {
    let execution = match admit_execution(coordination, admitted.candidate) {
        Ok(execution) => execution,
        Err(denial) => return RecoveryCheckpointResidueOutcome::DeniedBeforeEffect(denial),
    };
    let (dispatched, plan) = match execution.into_execution_parts(None) {
        Ok(parts) => parts,
        Err(_) => {
            return RecoveryCheckpointResidueOutcome::DeniedBeforeEffect(
                RecoveryCheckpointResidueDenial::Admission,
            )
        }
    };
    let physical = execute_recovery_cleanup_removal(media, admitted.request, plan.binding());
    match physical {
        BackendRecoveryCleanupRemovalOutcome::Completed(completed) => {
            let completion = plan.complete(completed.queue());
            let posture = completion_posture(&completion);
            settle(
                coordination,
                PhysicalExecutorDispatch::new(
                    dispatched,
                    PhysicalExecutorOutcome::CheckpointCompleted {
                        physical: CompletedPhysicalCheckpointAction::new(
                            PhysicalCheckpointRecoveryAction::RemoveCandidate,
                            completed.operation(),
                            MediaOperationRole::Delete,
                            0,
                        ),
                        completion,
                    },
                    PhysicalEffectRecoveryObligation::Cleared,
                ),
            );
            if posture == PhysicalWorkCompletionPosture::Bound {
                RecoveryCheckpointResidueOutcome::Removed {
                    candidate: admitted.candidate,
                    candidate_digest: admitted.candidate_digest,
                }
            } else {
                RecoveryCheckpointResidueOutcome::Indeterminate
            }
        }
        BackendRecoveryCleanupRemovalOutcome::DeniedBeforeEffect(denied) => {
            let completion = denied
                .queue()
                .map(|queue| completion_posture(&plan.complete(queue)));
            settle(
                coordination,
                PhysicalExecutorDispatch::new(
                    dispatched,
                    PhysicalExecutorOutcome::DeniedBeforeEffect {
                        failure: denied.failure(),
                    },
                    PhysicalEffectRecoveryObligation::Cleared,
                ),
            );
            if completion.is_some_and(|posture| posture != PhysicalWorkCompletionPosture::Bound) {
                RecoveryCheckpointResidueOutcome::Indeterminate
            } else {
                RecoveryCheckpointResidueOutcome::DeniedBeforeEffect(
                    RecoveryCheckpointResidueDenial::Backend(denied.failure()),
                )
            }
        }
        BackendRecoveryCleanupRemovalOutcome::Indeterminate(indeterminate) => {
            let _completion = plan.complete(indeterminate.queue());
            settle(
                coordination,
                PhysicalExecutorDispatch::new(
                    dispatched,
                    PhysicalExecutorOutcome::CheckpointIndeterminate(
                        IndeterminatePhysicalCheckpointAction::new(
                            PhysicalCheckpointRecoveryAction::RemoveCandidate,
                            indeterminate.operation(),
                            MediaOperationRole::Delete,
                            0,
                            indeterminate.failure(),
                        ),
                    ),
                    PhysicalEffectRecoveryObligation::Cleared,
                ),
            );
            RecoveryCheckpointResidueOutcome::Indeterminate
        }
    }
}

fn admit_execution(
    coordination: &PhysicalRecoveryCoordination,
    candidate: PhysicalCheckpointIdentity,
) -> Result<crate::physical_runtime::ResourceAdmittedPhysicalWork, RecoveryCheckpointResidueDenial>
{
    let scope =
        PhysicalCheckpointWorkScope::new(candidate, PhysicalCheckpointWorkAction::RemoveCandidate)
            .ok_or(RecoveryCheckpointResidueDenial::Admission)?;
    let request = PhysicalMutationWorkRequest::checkpoint_capture(
        scope,
        coordination.bases[4].clone(),
        coordination.work_security,
    )
    .map_err(|_| RecoveryCheckpointResidueDenial::Admission)?;
    let receipt = match coordination
        .submission
        .mutation_submission()
        .submit(request)
        .into_raw()
    {
        TransitionOutcome::Success(receipt) => receipt,
        _ => return Err(RecoveryCheckpointResidueDenial::Admission),
    };
    let receipt_identity = receipt.identity();
    let admitted = PhysicalWorkAdmission::admit_recovery(
        &coordination.submission,
        receipt,
        &coordination.admission,
    )
    .map_err(|_| {
        let _ = coordination
            .submission
            .cancel_before_dispatch(receipt_identity);
        RecoveryCheckpointResidueDenial::Admission
    })?;
    let ready = match coordination.readiness.request(admitted) {
        Ok(ready) => ready,
        Err(_) => {
            let _ = coordination
                .submission
                .cancel_before_dispatch(receipt_identity);
            return Err(RecoveryCheckpointResidueDenial::Admission);
        }
    };
    let consumer = ready.consumer_handle();
    if PhysicalWorkAdmission::require_current_recovery(&coordination.submission, ready.intent())
        .is_err()
    {
        cancel(coordination, consumer);
        return Err(RecoveryCheckpointResidueDenial::Admission);
    }
    let route = PhysicalDispatchRoute::Background(PhysicalBackgroundFamily::Checkpoint);
    match coordination.dispatch.admit(ready, route) {
        Ok(work) => Ok(work),
        Err(_) => {
            cancel(coordination, consumer);
            Err(RecoveryCheckpointResidueDenial::Dispatch)
        }
    }
}

fn cancel(
    coordination: &PhysicalRecoveryCoordination,
    consumer: crate::physical_runtime::PhysicalWorkConsumerHandle,
) {
    let _ = coordination
        .submission
        .cancel_before_dispatch(consumer.identity());
}
