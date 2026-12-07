use worth_proof::TransitionOutcome;

use crate::physical_runtime::{
    PhysicalDispatchRoute, PhysicalMutationWorkRequest, PhysicalWorkAdmission,
    PhysicalWorkConsumerHandle, PhysicalWorkScope, ResourceAdmittedPhysicalWork,
};

use super::super::{
    PhysicalRecoveryPublicationCommandDenial, PhysicalRecoveryPublicationCommandDenialKind,
    PhysicalRecoveryPublicationCommandOutcome, PhysicalRecoveryPublicationCommandStage,
};
use crate::physical_runtime::recovery_coordination::PhysicalRecoveryCoordination;

pub(super) fn admit(
    coordination: &PhysicalRecoveryCoordination,
    stage: PhysicalRecoveryPublicationCommandStage,
    scope: PhysicalWorkScope,
) -> Result<ResourceAdmittedPhysicalWork, PhysicalRecoveryPublicationCommandOutcome> {
    let request = PhysicalMutationWorkRequest::recovery_root_publication(
        scope,
        coordination.bases[2].clone(),
        coordination.work_security,
    )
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
    let route = match stage {
        PhysicalRecoveryPublicationCommandStage::CandidateMaterialization => {
            PhysicalDispatchRoute::RootCandidateMaterialization
        }
        PhysicalRecoveryPublicationCommandStage::CandidateSynchronization => {
            PhysicalDispatchRoute::RootCandidateSync
        }
        PhysicalRecoveryPublicationCommandStage::RootProtocolReplacement => {
            PhysicalDispatchRoute::RootCatalogReplacement
        }
        // A durable candidate removal is an unlink completed by the staging
        // directory synchronization, the namespace route's own effect class.
        PhysicalRecoveryPublicationCommandStage::RecordNamespaceSynchronization
        | PhysicalRecoveryPublicationCommandStage::StagingResidueRemoval => {
            PhysicalDispatchRoute::RootNamespaceSync
        }
    };
    if let Err(denial) =
        PhysicalWorkAdmission::require_current_recovery(&coordination.submission, ready.intent())
    {
        cancel_consumer(coordination, consumer);
        return Err(pre_effect(stage, denial));
    }
    match coordination.dispatch.admit(ready, route) {
        Ok(work) => Ok(work),
        Err(denial) => {
            cancel_consumer(coordination, consumer);
            Err(completion(stage, denial))
        }
    }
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
    stage: PhysicalRecoveryPublicationCommandStage,
) -> PhysicalRecoveryPublicationCommandOutcome {
    denied(
        stage,
        PhysicalRecoveryPublicationCommandDenialKind::Submission,
    )
}

fn pre_effect(
    stage: PhysicalRecoveryPublicationCommandStage,
    denial: crate::physical_runtime::PhysicalWorkPreEffectDenial,
) -> PhysicalRecoveryPublicationCommandOutcome {
    denied(
        stage,
        PhysicalRecoveryPublicationCommandDenialKind::PreEffect(denial),
    )
}

fn completion(
    stage: PhysicalRecoveryPublicationCommandStage,
    denial: crate::physical_runtime::PhysicalDispatchDenial,
) -> PhysicalRecoveryPublicationCommandOutcome {
    denied(
        stage,
        PhysicalRecoveryPublicationCommandDenialKind::Dispatch(denial),
    )
}

fn denied(
    stage: PhysicalRecoveryPublicationCommandStage,
    denial: PhysicalRecoveryPublicationCommandDenialKind,
) -> PhysicalRecoveryPublicationCommandOutcome {
    PhysicalRecoveryPublicationCommandOutcome::DeniedBeforeEffect(
        PhysicalRecoveryPublicationCommandDenial::new(
            stage,
            denial,
            Box::new([]),
            None,
            None,
            None,
        ),
    )
}
