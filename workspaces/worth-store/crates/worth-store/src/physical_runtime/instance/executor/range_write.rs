use worth_store_physical_backend::{
    BackendQueueExecutionAdaptation, ScheduledArtifactRangeWriteOutcome,
};

use super::recovery_obligation::completion_recovery;
use super::PhysicalWorkExecutor;
use crate::physical_runtime::{
    record_serving::frames::artifact_tree::PhysicalRecordArtifactTree,
    PhysicalEffectRecoveryObligation, PhysicalExecutorDispatch, PhysicalExecutorOutcome,
    PhysicalWriteExecutorCommand,
};

/// Whether a durable root may read the bytes a range write replaces.
enum RangeDestination {
    MayBeRead,
    /// A freshly allocated arena extent: free space no durable root reads.
    Allocated(crate::physical_runtime::record_serving::arena::UnreachedExtentAllocation),
}

#[derive(Clone, Copy)]
enum PhysicalRangeWriteRole {
    ExactWrite,
    Publication,
}

impl PhysicalWorkExecutor {
    pub(super) fn dispatch_exact_write(
        &self,
        command: PhysicalWriteExecutorCommand,
    ) -> Result<PhysicalExecutorDispatch, crate::physical_runtime::PhysicalWorkPreEffectDenial>
    {
        self.dispatch_range_write(
            command,
            PhysicalRangeWriteRole::ExactWrite,
            RangeDestination::MayBeRead,
        )
    }

    pub(super) fn dispatch_publication_write(
        &self,
        command: PhysicalWriteExecutorCommand,
    ) -> Result<PhysicalExecutorDispatch, crate::physical_runtime::PhysicalWorkPreEffectDenial>
    {
        self.dispatch_range_write(
            command,
            PhysicalRangeWriteRole::Publication,
            RangeDestination::MayBeRead,
        )
    }

    /// Writes a freshly allocated extent of an existing arena: free space no
    /// durable root reads.
    pub(super) fn dispatch_allocated_extent_write(
        &self,
        mut command: PhysicalWriteExecutorCommand,
    ) -> Result<PhysicalExecutorDispatch, crate::physical_runtime::PhysicalWorkPreEffectDenial>
    {
        let allocation = command
            .extent_allocation
            .take()
            .filter(|allocation| allocation.admits(command.coordinate))
            .ok_or(
                crate::physical_runtime::PhysicalWorkPreEffectDenial::RecoveryJournalUnavailable,
            )?;
        self.dispatch_range_write(
            command,
            PhysicalRangeWriteRole::Publication,
            RangeDestination::Allocated(allocation),
        )
    }

    fn dispatch_range_write(
        &self,
        command: PhysicalWriteExecutorCommand,
        role: PhysicalRangeWriteRole,
        destination: RangeDestination,
    ) -> Result<PhysicalExecutorDispatch, crate::physical_runtime::PhysicalWorkPreEffectDenial>
    {
        let PhysicalWriteExecutorCommand {
            work,
            coordinate,
            payload,
            payload_digest,
            retirement_retry,
            extent_allocation: _,
        } = command;
        let durability = write_durability(work.intent().durability());
        #[cfg(feature = "certification-test-authority")]
        let cache = (coordinate.artifact()
            == worth_store_physical_format::RecordArtifactFile::BootstrapCatalog)
            .then(|| self.frame_cache())
            .flatten();
        #[cfg(feature = "certification-test-authority")]
        let _catalog_write = cache.as_ref().map(|cache| {
            let guard = cache.catalog_write();
            cache.invalidate_catalog();
            guard
        });
        let effect = self.admit_effect(&work)?;
        let (dispatched, plan) = work.into_execution_parts(Some(payload_digest))?;
        let prepared = match &destination {
            RangeDestination::MayBeRead => self.prepare_effect_recovery(
                &dispatched,
                crate::physical_runtime::PhysicalWorkRecoveryTarget::Range(coordinate),
                Some(payload_digest),
            )?,
            RangeDestination::Allocated(allocation) => {
                debug_assert!(allocation.admits(coordinate));
                self.prepare_unreached_range_recovery(&dispatched, coordinate, payload_digest)?
            }
        };
        let tree = PhysicalRecordArtifactTree::new(&self.media);
        let physical = if retirement_retry.is_some() {
            tree.write_retirement_candidate_retry(
                coordinate,
                &payload,
                plan.binding(),
                BackendQueueExecutionAdaptation::None,
                durability,
            )
        } else {
            tree.write_scheduled_foreground_exact_at(
                coordinate,
                &payload,
                plan.binding(),
                BackendQueueExecutionAdaptation::None,
                durability,
            )
        };
        #[cfg(feature = "certification-test-authority")]
        drop(_catalog_write);
        drop(effect);
        if matches!(
            physical,
            ScheduledArtifactRangeWriteOutcome::DeniedBeforeEffect(_)
        ) {
            // A write denied before its effect may have found its arena gone.
            self.arenas.forget(coordinate.artifact());
        }
        let (outcome, physical_recovery) = self.classify_range_write(plan, physical, role);
        let recovery = self.finish_effect_recovery(prepared, physical_recovery);
        Ok(PhysicalExecutorDispatch::new(dispatched, outcome, recovery))
    }

    fn classify_range_write(
        &self,
        plan: crate::physical_runtime::PhysicalDispatchPlan,
        physical: ScheduledArtifactRangeWriteOutcome,
        role: PhysicalRangeWriteRole,
    ) -> (PhysicalExecutorOutcome, PhysicalEffectRecoveryObligation) {
        match physical {
            ScheduledArtifactRangeWriteOutcome::Completed(completed) => {
                let physical = completed.physical().clone();
                #[cfg(feature = "certification-test-authority")]
                if matches!(role, PhysicalRangeWriteRole::ExactWrite) {
                    self.certification_yieldpoints.pause(
                        super::CertificationPhysicalExecutionCheckpoint::
                            AfterExactWriteBeforeSchedulerSettlement,
                    );
                }
                let completion = plan.complete(completed.queue());
                let recovery = completion_recovery(&completion);
                let outcome = match role {
                    PhysicalRangeWriteRole::ExactWrite => PhysicalExecutorOutcome::WriteCompleted {
                        physical,
                        completion,
                    },
                    PhysicalRangeWriteRole::Publication => {
                        PhysicalExecutorOutcome::PublicationCompleted {
                            physical,
                            completion,
                        }
                    }
                };
                (outcome, recovery)
            }
            ScheduledArtifactRangeWriteOutcome::DeniedBeforeEffect(failure) => (
                PhysicalExecutorOutcome::DeniedBeforeEffect { failure },
                PhysicalEffectRecoveryObligation::Cleared,
            ),
            ScheduledArtifactRangeWriteOutcome::Indeterminate(failure) => (
                PhysicalExecutorOutcome::Indeterminate(failure),
                PhysicalEffectRecoveryObligation::Retained,
            ),
        }
    }
}

fn write_durability(
    requirement: crate::physical_runtime::PhysicalWorkDurabilityRequirement,
) -> worth_store_physical_backend::ArtifactRangeWriteDurabilityRequirement {
    match requirement {
        crate::physical_runtime::PhysicalWorkDurabilityRequirement::ArtifactRangeWrite(
            durability,
        ) => durability,
        crate::physical_runtime::PhysicalWorkDurabilityRequirement::ReadOnly => {
            unreachable!("write commands admit mutation durability")
        }
        crate::physical_runtime::PhysicalWorkDurabilityRequirement::WalAppend => {
            unreachable!("WAL append commands use the dedicated WAL executor")
        }
        crate::physical_runtime::PhysicalWorkDurabilityRequirement::WalDurabilityBarrier => {
            unreachable!("WAL barrier commands use the dedicated WAL barrier executor")
        }
        crate::physical_runtime::PhysicalWorkDurabilityRequirement::CheckpointCapture => {
            unreachable!("checkpoint commands use the dedicated checkpoint executor")
        }
        crate::physical_runtime::PhysicalWorkDurabilityRequirement::WalReclamation => {
            unreachable!("WAL reclamation commands use the dedicated reclamation executor")
        }
        crate::physical_runtime::PhysicalWorkDurabilityRequirement::RootPublication => {
            unreachable!("root publication commands use the dedicated root executor")
        }
    }
}
