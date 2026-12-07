use worth_proof::TransitionOutcome;
use worth_store_physical_backend::ArtifactRangeWriteDurabilityRequirement;

use crate::physical_runtime::{
    PhysicalDispatchRoute, PhysicalMutationWorkRequest, PhysicalWorkAdmission,
    PhysicalWorkConsumerHandle, PhysicalWorkScope, ResourceAdmittedPhysicalWork,
};

use super::super::{
    PhysicalRecoveryStagingCommandDenial, PhysicalRecoveryStagingCommandDenialKind,
    PhysicalRecoveryStagingCommandOutcome, PhysicalRecoveryStagingCommandStage,
};
use crate::physical_runtime::recovery_coordination::PhysicalRecoveryCoordination;

pub(super) fn admit(
    coordination: &PhysicalRecoveryCoordination,
    stage: PhysicalRecoveryStagingCommandStage,
    scope: PhysicalWorkScope,
    durability: ArtifactRangeWriteDurabilityRequirement,
    synchronization: bool,
) -> Result<ResourceAdmittedPhysicalWork, PhysicalRecoveryStagingCommandOutcome> {
    let request = if synchronization {
        PhysicalMutationWorkRequest::publication(
            scope,
            coordination.bases[1].clone(),
            coordination.work_security,
            durability,
        )
    } else {
        PhysicalMutationWorkRequest::recovery_exact_write(
            scope,
            coordination.bases[1].clone(),
            coordination.work_security,
            durability,
        )
    }
    .map_err(|_| submission_denial(stage))?;
    let receipt = match coordination
        .submission
        .mutation_submission()
        .submit(request)
        .into_raw()
    {
        TransitionOutcome::Success(receipt) => receipt,
        _ => return Err(submission_denial(stage)),
    };
    let admitted = PhysicalWorkAdmission::admit_recovery(
        &coordination.submission,
        receipt,
        &coordination.admission,
    )
    .map_err(|denial| pre_effect(stage, denial))?;
    let ready = match coordination.readiness.request(admitted) {
        Ok(ready) => ready,
        Err(denial) => return Err(pre_effect(stage, denial)),
    };
    let consumer = ready.consumer_handle();
    if let Err(denial) =
        PhysicalWorkAdmission::require_current_recovery(&coordination.submission, ready.intent())
    {
        cancel_consumer(coordination, consumer);
        return Err(pre_effect(stage, denial));
    }
    coordination
        .dispatch
        .admit(ready, PhysicalDispatchRoute::RecordWrite)
        .map_err(|denial| {
            cancel_consumer(coordination, consumer);
            dispatch(stage, denial)
        })
}

fn cancel_consumer(
    coordination: &PhysicalRecoveryCoordination,
    consumer: PhysicalWorkConsumerHandle,
) {
    let _ = coordination
        .submission
        .cancel_before_dispatch(consumer.identity());
}

fn submission_denial(
    stage: PhysicalRecoveryStagingCommandStage,
) -> PhysicalRecoveryStagingCommandOutcome {
    denied(stage, PhysicalRecoveryStagingCommandDenialKind::Submission)
}

fn pre_effect(
    stage: PhysicalRecoveryStagingCommandStage,
    denial: crate::physical_runtime::PhysicalWorkPreEffectDenial,
) -> PhysicalRecoveryStagingCommandOutcome {
    denied(
        stage,
        PhysicalRecoveryStagingCommandDenialKind::PreEffect(denial),
    )
}

fn dispatch(
    stage: PhysicalRecoveryStagingCommandStage,
    denial: crate::physical_runtime::PhysicalDispatchDenial,
) -> PhysicalRecoveryStagingCommandOutcome {
    denied(
        stage,
        PhysicalRecoveryStagingCommandDenialKind::Dispatch(denial),
    )
}

fn denied(
    stage: PhysicalRecoveryStagingCommandStage,
    denial: PhysicalRecoveryStagingCommandDenialKind,
) -> PhysicalRecoveryStagingCommandOutcome {
    PhysicalRecoveryStagingCommandOutcome::DeniedBeforeEffect(
        PhysicalRecoveryStagingCommandDenial::new(stage, denial, None, None),
    )
}
