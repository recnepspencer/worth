use worth_store_io_scheduler::execute_ready_queue_plan;
use worth_store_physical_backend::{
    BackendQueueExecutionAdaptation, ScheduledArtifactNewWriteOutcome,
    ScheduledArtifactTreePublicationEffectOutcome,
};

use super::{recovery_obligation::scheduler_recovery, PhysicalWorkExecutor};
use crate::physical_runtime::{
    record_serving::residency::artifact_tree::PhysicalRecordArtifactTree,
    PhysicalEffectRecoveryObligation, PhysicalExecutorDispatch, PhysicalExecutorOutcome,
    PhysicalPublicationEffect, PhysicalPublicationExecutorCommand, PhysicalWriteExecutorCommand,
};

impl PhysicalWorkExecutor {
    pub(super) fn dispatch_new_artifact(
        &self,
        command: PhysicalWriteExecutorCommand,
    ) -> Result<PhysicalExecutorDispatch, crate::physical_runtime::PhysicalWorkPreEffectDenial>
    {
        let tree = PhysicalRecordArtifactTree::new(&self.media);
        if writes_existing_allocated_range(
            &self.arenas,
            &tree,
            command.coordinate,
            command.extent_allocation.as_ref(),
        ) {
            return self.dispatch_allocated_extent_write(command);
        }
        if command.retirement_retry.is_some()
            && tree
                .file_exists(command.coordinate.artifact())
                .unwrap_or(false)
        {
            return self.dispatch_publication_write(command);
        }
        let PhysicalWriteExecutorCommand {
            work,
            coordinate,
            payload,
            payload_digest,
            retirement_retry: _,
            extent_allocation: _,
        } = command;
        let (dispatched, plan) = work.into_execution_parts(Some(payload_digest))?;
        // The write creates its artifact: no durable root reads a file that
        // did not exist.
        let prepared =
            self.prepare_unreached_range_recovery(&dispatched, coordinate, payload_digest)?;
        let physical = tree.write_scheduled_new_exact(
            coordinate,
            &payload,
            plan.backend_completion_binding()
                .backend_execution_binding(),
            BackendQueueExecutionAdaptation::None,
        );
        let (outcome, physical_recovery) = match physical {
            ScheduledArtifactNewWriteOutcome::Completed(completed) => {
                let physical = completed.physical().clone();
                let scheduler = execute_ready_queue_plan(plan, completed.queue());
                let recovery = scheduler_recovery(&scheduler);
                (
                    PhysicalExecutorOutcome::NewArtifactCompleted {
                        physical,
                        coordinate,
                        scheduler,
                    },
                    recovery,
                )
            }
            ScheduledArtifactNewWriteOutcome::DeniedBeforeEffect(failure) => (
                PhysicalExecutorOutcome::DeniedBeforeEffect {
                    failure,
                    retry: crate::physical_runtime::work::PhysicalRetryPayload::NewArtifact(
                        payload,
                    ),
                },
                PhysicalEffectRecoveryObligation::Cleared,
            ),
            ScheduledArtifactNewWriteOutcome::Indeterminate(physical) => (
                PhysicalExecutorOutcome::NewArtifactIndeterminate {
                    physical,
                    coordinate,
                },
                PhysicalEffectRecoveryObligation::Retained,
            ),
        };
        let recovery = self.finish_effect_recovery(prepared, physical_recovery);
        Ok(PhysicalExecutorDispatch::new(dispatched, outcome, recovery))
    }

    pub(super) fn dispatch_publication_effect(
        &self,
        command: PhysicalPublicationExecutorCommand,
        root_publication: bool,
    ) -> Result<PhysicalExecutorDispatch, crate::physical_runtime::PhysicalWorkPreEffectDenial>
    {
        let PhysicalPublicationExecutorCommand {
            work,
            artifact,
            effect,
        } = command;
        let (dispatched, plan) = work.into_execution_parts(None)?;
        if matches!(effect, PhysicalPublicationEffect::RemoveArtifact) {
            self.arenas.forget(artifact);
        }
        let target = publication_recovery_target(effect, artifact);
        let prepared = self.prepare_effect_recovery(&dispatched, target, None)?;
        let tree = PhysicalRecordArtifactTree::new(&self.media);
        let binding = plan
            .backend_completion_binding()
            .backend_execution_binding();
        let physical = match effect {
            PhysicalPublicationEffect::SynchronizeArtifact => tree.synchronize_scheduled_artifact(
                artifact,
                binding,
                BackendQueueExecutionAdaptation::None,
            ),
            PhysicalPublicationEffect::SynchronizeArtifactParent => tree
                .synchronize_scheduled_artifact_parent(
                    artifact,
                    binding,
                    BackendQueueExecutionAdaptation::None,
                ),
            PhysicalPublicationEffect::ReplaceCatalog => tree.replace_scheduled_catalog(
                artifact,
                binding,
                BackendQueueExecutionAdaptation::None,
            ),
            PhysicalPublicationEffect::SynchronizeRecordFamily => tree
                .synchronize_scheduled_record_family(
                    binding,
                    BackendQueueExecutionAdaptation::None,
                ),
            PhysicalPublicationEffect::RemoveArtifact => tree.remove_scheduled_artifact(
                artifact,
                binding,
                BackendQueueExecutionAdaptation::None,
            ),
        };
        #[cfg(feature = "certification-test-authority")]
        if matches!(effect, PhysicalPublicationEffect::ReplaceCatalog)
            && matches!(
                &physical,
                ScheduledArtifactTreePublicationEffectOutcome::Completed(_)
            )
        {
            self.certification_yieldpoints.pause(
                crate::physical_runtime::certification::
                    CertificationPhysicalExecutionCheckpoint::
                        AfterCatalogReplacementBeforeSchedulerSettlement,
            );
        }
        let (outcome, physical_recovery) =
            classify_publication_effect(plan, physical, artifact, effect, root_publication);
        let recovery = self.finish_effect_recovery(prepared, physical_recovery);
        Ok(PhysicalExecutorDispatch::new(dispatched, outcome, recovery))
    }
}

/// Whether an allocated extent goes into an arena already on media.
fn writes_existing_allocated_range(
    arenas: &super::arena_presence::ExtentArenaPresence,
    tree: &PhysicalRecordArtifactTree<'_>,
    coordinate: worth_store_physical_format::RecordFrameCoordinate,
    allocation: Option<&crate::physical_runtime::record_serving::arena::UnreachedExtentAllocation>,
) -> bool {
    allocation.is_some_and(|proof| proof.admits(coordinate))
        && arenas.exists(coordinate.artifact(), || {
            tree.file_exists(coordinate.artifact()).unwrap_or(false)
        })
}

fn classify_publication_effect(
    plan: worth_store_io_scheduler::QueueExecutionReadyPlan,
    physical: ScheduledArtifactTreePublicationEffectOutcome,
    artifact: worth_store_physical_format::RecordArtifactFile,
    effect: PhysicalPublicationEffect,
    root_publication: bool,
) -> (PhysicalExecutorOutcome, PhysicalEffectRecoveryObligation) {
    match physical {
        ScheduledArtifactTreePublicationEffectOutcome::Completed(completed) => {
            let physical = completed.physical().clone();
            let scheduler = execute_ready_queue_plan(plan, completed.queue());
            let recovery = scheduler_recovery(&scheduler);
            (
                PhysicalExecutorOutcome::PublicationEffectCompleted {
                    physical:
                        crate::physical_runtime::work::CompletedPhysicalPublicationEffect::new(
                            physical, artifact, effect,
                        ),
                    scheduler,
                },
                recovery,
            )
        }
        ScheduledArtifactTreePublicationEffectOutcome::DeniedBeforeEffect(failure) => (
            PhysicalExecutorOutcome::DeniedBeforeEffect {
                failure,
                retry: if root_publication {
                    crate::physical_runtime::work::PhysicalRetryPayload::RootPublicationEffect
                } else {
                    crate::physical_runtime::work::PhysicalRetryPayload::PublicationEffect(effect)
                },
            },
            PhysicalEffectRecoveryObligation::Cleared,
        ),
        ScheduledArtifactTreePublicationEffectOutcome::Indeterminate(failure) => (
            PhysicalExecutorOutcome::PublicationEffectIndeterminate(
                crate::physical_runtime::work::IndeterminatePhysicalPublicationEffect::new(
                    failure, artifact, effect,
                ),
            ),
            PhysicalEffectRecoveryObligation::Retained,
        ),
    }
}

fn publication_recovery_target(
    effect: PhysicalPublicationEffect,
    artifact: worth_store_physical_format::RecordArtifactFile,
) -> crate::physical_runtime::PhysicalWorkRecoveryTarget {
    match effect {
        PhysicalPublicationEffect::SynchronizeArtifact => {
            crate::physical_runtime::PhysicalWorkRecoveryTarget::ArtifactFileSynchronization(
                artifact,
            )
        }
        PhysicalPublicationEffect::SynchronizeArtifactParent => {
            crate::physical_runtime::PhysicalWorkRecoveryTarget::ArtifactParentSynchronization(
                artifact,
            )
        }
        PhysicalPublicationEffect::ReplaceCatalog => {
            crate::physical_runtime::PhysicalWorkRecoveryTarget::CatalogReplacement(artifact)
        }
        PhysicalPublicationEffect::SynchronizeRecordFamily => {
            crate::physical_runtime::PhysicalWorkRecoveryTarget::RecordNamespaceSynchronization
        }
        PhysicalPublicationEffect::RemoveArtifact => {
            crate::physical_runtime::PhysicalWorkRecoveryTarget::ArtifactRemoval(artifact)
        }
    }
}

#[cfg(test)]
mod tests;
