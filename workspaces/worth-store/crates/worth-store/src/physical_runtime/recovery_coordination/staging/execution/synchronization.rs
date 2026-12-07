use worth_store_physical_backend::RecoveryStagingSynchronizationOutcome;

use crate::physical_runtime::recovery_coordination::{
    PhysicalRecoveryCoordination, RecoveryStagingSynchronizationOccurrence,
};
use crate::physical_runtime::work::{
    IndeterminatePhysicalPublicationEffect, PhysicalEffectRecoveryObligation,
    PhysicalExecutorDispatch, PhysicalExecutorOutcome,
};
use crate::physical_runtime::{
    PhysicalPublicationEffect, PhysicalWorkCompletionPosture, PhysicalWorkScope,
};

use super::super::{
    CompletedPhysicalRecoveryStagingCommand, PhysicalRecoveryStagingCommand,
    PhysicalRecoveryStagingCommandDenialKind, PhysicalRecoveryStagingCommandIndeterminate,
    PhysicalRecoveryStagingCommandOutcome, PhysicalRecoveryStagingCommandStage,
    PhysicalRecoveryStagingMaterialization, PhysicalRecoveryStagingMaterializationEvidence,
};
use super::outcome::{attach_materialization, denied, pre_effect};

pub(super) fn execute(
    coordination: &PhysicalRecoveryCoordination,
    media: &worth_store_physical_backend::AdmittedRecoveryFilesystemMedia,
    command: PhysicalRecoveryStagingCommand<'_>,
    materialization: PhysicalRecoveryStagingMaterialization,
) -> PhysicalRecoveryStagingCommandOutcome {
    let work = match super::admission::admit(
        coordination,
        PhysicalRecoveryStagingCommandStage::Synchronization,
        PhysicalWorkScope::artifact(command.artifact),
        worth_store_physical_backend::ArtifactRangeWriteDurabilityRequirement::FileDataSynchronization,
        true,
    ) {
        Ok(work) => work,
        Err(outcome) => return attach_materialization(outcome, materialization),
    };
    let work_identity = work.intent().identity();
    let (dispatched, plan) = match work.into_execution_parts(None) {
        Ok(parts) => parts,
        Err(denial) => {
            return attach_materialization(
                pre_effect(PhysicalRecoveryStagingCommandStage::Synchronization, denial),
                materialization,
            )
        }
    };
    match media.synchronize_recovery_artifact_scheduled(command.artifact, plan.binding()) {
        RecoveryStagingSynchronizationOutcome::Completed(completed) => {
            let physical = completed.physical().clone();
            let completion = plan.complete(completed.queue());
            let posture = completion_posture(&completion);
            let dispatch = PhysicalExecutorDispatch::new(
                dispatched,
                PhysicalExecutorOutcome::PublicationEffectCompleted {
                    physical: crate::physical_runtime::CompletedPhysicalPublicationEffect::new(
                        physical.clone(),
                        command.artifact,
                        PhysicalPublicationEffect::SynchronizeArtifact,
                    ),
                    completion,
                },
                PhysicalEffectRecoveryObligation::Cleared,
            );
            crate::physical_runtime::recovery_coordination::settlement::settle(
                coordination,
                dispatch,
            );
            if posture != PhysicalWorkCompletionPosture::Bound {
                return PhysicalRecoveryStagingCommandOutcome::Indeterminate(
                    PhysicalRecoveryStagingCommandIndeterminate::Dispatch {
                        stage: PhysicalRecoveryStagingCommandStage::Synchronization,
                        materialization: Some(
                            PhysicalRecoveryStagingMaterializationEvidence::Performed(
                                materialization,
                            ),
                        ),
                        synchronization: Some(physical),
                        posture,
                    },
                );
            }
            let wait = coordination.pause_at(
                crate::physical_runtime::PhysicalRecoveryYieldpointStage::StagingSynchronization,
            );
            if wait.is_interrupted() {
                return PhysicalRecoveryStagingCommandOutcome::Indeterminate(
                    PhysicalRecoveryStagingCommandIndeterminate::Yieldpoint {
                        stage: PhysicalRecoveryStagingCommandStage::Synchronization,
                        materialization: Some(
                            PhysicalRecoveryStagingMaterializationEvidence::Performed(
                                materialization,
                            ),
                        ),
                        synchronization: Some(physical),
                        wait,
                    },
                );
            }
            let performed = crate::physical_runtime::recovery_coordination::PerformedRecoveryPhysicalEffect::record_synchronization(
                RecoveryStagingSynchronizationOccurrence::new(
                    coordination.session_identity(),
                    command.plan,
                    command.staging_generation,
                    command.ordinal,
                    physical,
                    work_identity,
                    posture,
                ),
            );
            PhysicalRecoveryStagingCommandOutcome::Completed(
                CompletedPhysicalRecoveryStagingCommand::new(materialization, performed),
            )
        }
        RecoveryStagingSynchronizationOutcome::DeniedBeforeEffect(failure) => {
            let completion = failure.queue().map(|queue| plan.complete(queue));
            let posture = completion.as_ref().map(completion_posture);
            let physical_failure = failure.failure();
            crate::physical_runtime::recovery_coordination::settlement::settle(
                coordination,
                PhysicalExecutorDispatch::new(
                    dispatched,
                    PhysicalExecutorOutcome::DeniedBeforeEffect {
                        failure: physical_failure,
                    },
                    PhysicalEffectRecoveryObligation::Cleared,
                ),
            );
            denied(
                PhysicalRecoveryStagingCommandStage::Synchronization,
                PhysicalRecoveryStagingCommandDenialKind::Media(physical_failure),
                Some(materialization),
                posture,
            )
        }
        RecoveryStagingSynchronizationOutcome::Indeterminate(physical) => {
            let completion = plan.complete(physical.queue());
            let posture = completion_posture(&completion);
            let retained = physical.physical().clone();
            crate::physical_runtime::recovery_coordination::settlement::settle(
                coordination,
                PhysicalExecutorDispatch::new(
                    dispatched,
                    PhysicalExecutorOutcome::PublicationEffectIndeterminate(
                        IndeterminatePhysicalPublicationEffect::new(
                            physical.physical().clone(),
                            command.artifact,
                            PhysicalPublicationEffect::SynchronizeArtifact,
                        ),
                    ),
                    PhysicalEffectRecoveryObligation::Retained,
                ),
            );
            PhysicalRecoveryStagingCommandOutcome::Indeterminate(
                PhysicalRecoveryStagingCommandIndeterminate::Synchronization {
                    physical: retained,
                    materialization,
                    completion: Some(posture),
                },
            )
        }
    }
}

fn completion_posture(
    outcome: &crate::physical_runtime::PhysicalDispatchCompletion,
) -> PhysicalWorkCompletionPosture {
    if matches!(
        outcome,
        crate::physical_runtime::PhysicalDispatchCompletion::Bound
    ) {
        PhysicalWorkCompletionPosture::Bound
    } else {
        PhysicalWorkCompletionPosture::Contradicted
    }
}
