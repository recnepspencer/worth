use crate::physical_runtime::PhysicalDispatchCompletion;
use worth_store_physical_backend::{
    CompletedScheduledRecoveryReopenRead, RecoveryReopenReadOutcome,
};

use crate::physical_runtime::recovery_coordination::settlement::settle;
use crate::physical_runtime::work::{
    PhysicalEffectRecoveryObligation, PhysicalExecutorDispatch, PhysicalExecutorOutcome,
};
use crate::physical_runtime::PhysicalWorkCompletionPosture;

use super::super::{
    PhysicalRecoveryFreshReopenDenial, PhysicalRecoveryFreshReopenDenialKind,
    PhysicalRecoveryFreshReopenStage,
};
use crate::physical_runtime::recovery_coordination::PhysicalRecoveryCoordination;

pub(super) struct CompletedRead {
    pub(super) physical: CompletedScheduledRecoveryReopenRead,
    pub(super) work: crate::physical_runtime::PhysicalWorkIdentity,
}

pub(super) fn execute(
    coordination: &PhysicalRecoveryCoordination,
    media: &worth_store_physical_backend::AdmittedRecoveryFilesystemMedia,
    stage: PhysicalRecoveryFreshReopenStage,
    generation: u64,
    maximum_bytes: u64,
) -> Result<CompletedRead, PhysicalRecoveryFreshReopenDenial> {
    let artifact = super::super::artifact(stage, generation);
    let work = super::super::admission::admit(
        coordination,
        crate::physical_runtime::PhysicalWorkScope::artifact(artifact),
    )
    .map_err(|kind| PhysicalRecoveryFreshReopenDenial::new(stage, kind, None, None, None))?;
    let work_identity = work.intent().identity();
    let (dispatched, plan) = work.into_execution_parts(None).map_err(|denial| {
        PhysicalRecoveryFreshReopenDenial::new(
            stage,
            PhysicalRecoveryFreshReopenDenialKind::PreEffect(denial),
            None,
            None,
            None,
        )
    })?;
    match media.read_recovery_artifact_scheduled(artifact, maximum_bytes, plan.binding()) {
        RecoveryReopenReadOutcome::Completed(completed) => {
            let queue = completed.queue();
            #[cfg(feature = "certification-test-authority")]
            let queue = if coordination.take_certification_reopen_scheduler_failure(stage) {
                queue.with_foreign_plan_binding_for_certification()
            } else {
                queue
            };
            let completion = plan.complete(queue);
            let posture = completion_posture(&completion);
            let dispatch = PhysicalExecutorDispatch::new(
                dispatched,
                PhysicalExecutorOutcome::ReadCompleted {
                    physical: completed.physical(),
                    bytes: completed.bytes().to_vec().into_boxed_slice(),
                    completion,
                },
                PhysicalEffectRecoveryObligation::Cleared,
            );
            settle(coordination, dispatch);
            if posture != PhysicalWorkCompletionPosture::Bound {
                return Err(completed_settlement_denial(
                    stage,
                    PhysicalRecoveryFreshReopenDenialKind::SchedulerSettlement(posture),
                    completed,
                ));
            }
            let wait = coordination.pause_at(match stage {
                PhysicalRecoveryFreshReopenStage::CurrentSelector => {
                    crate::physical_runtime::PhysicalRecoveryYieldpointStage::FreshReopenCurrentSelector
                }
                PhysicalRecoveryFreshReopenStage::RootManifest => {
                    crate::physical_runtime::PhysicalRecoveryYieldpointStage::FreshReopenRootManifest
                }
                PhysicalRecoveryFreshReopenStage::ExactBinding => unreachable!(
                    "exact binding is checked after selector and root reads"
                ),
            });
            if wait.is_interrupted() {
                return Err(completed_settlement_denial(
                    stage,
                    PhysicalRecoveryFreshReopenDenialKind::Yieldpoint(wait),
                    completed.clone(),
                ));
            }
            Ok(CompletedRead {
                physical: completed,
                work: work_identity,
            })
        }
        RecoveryReopenReadOutcome::Denied(denied) => {
            let _completion = denied.queue().map(|queue| plan.complete(queue));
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
            Err(PhysicalRecoveryFreshReopenDenial::new(
                stage,
                PhysicalRecoveryFreshReopenDenialKind::Media(denied.failure()),
                None,
                None,
                Some(denied),
            ))
        }
    }
}

fn completed_settlement_denial(
    stage: PhysicalRecoveryFreshReopenStage,
    kind: PhysicalRecoveryFreshReopenDenialKind,
    completed: CompletedScheduledRecoveryReopenRead,
) -> PhysicalRecoveryFreshReopenDenial {
    let (selector, root) = match stage {
        PhysicalRecoveryFreshReopenStage::CurrentSelector => (Some(completed), None),
        PhysicalRecoveryFreshReopenStage::RootManifest => (None, Some(completed)),
        PhysicalRecoveryFreshReopenStage::ExactBinding => {
            unreachable!("exact binding is not a physical read stage")
        }
    };
    PhysicalRecoveryFreshReopenDenial::new(stage, kind, selector, root, None)
}

fn completion_posture(outcome: &PhysicalDispatchCompletion) -> PhysicalWorkCompletionPosture {
    if matches!(outcome, PhysicalDispatchCompletion::Bound) {
        PhysicalWorkCompletionPosture::Bound
    } else {
        PhysicalWorkCompletionPosture::Contradicted
    }
}
