use worth_store_io_scheduler::execute_ready_queue_plan;
use worth_store_physical_backend::{
    BackendQueueExecutionAdaptation, ScheduledArtifactTreePublicationEffectOutcome,
};

use super::{recovery_obligation::scheduler_recovery, PhysicalWorkExecutor};
use crate::physical_runtime::{
    PhysicalEffectRecoveryObligation, PhysicalExecutorDispatch, PhysicalExecutorOutcome,
    PhysicalWalBarrierExecutorCommand,
};

impl PhysicalWorkExecutor {
    pub(super) fn dispatch_wal_barrier(
        &self,
        command: PhysicalWalBarrierExecutorCommand,
    ) -> Result<PhysicalExecutorDispatch, crate::physical_runtime::PhysicalWorkPreEffectDenial>
    {
        let PhysicalWalBarrierExecutorCommand {
            work,
            artifact,
            binding_digest,
            strength,
        } = command;
        let scope = work
            .intent()
            .scope()
            .wal_barrier_target()
            .expect("WAL barrier commands carry exact WAL barrier scope");
        let effect = self.admit_effect(&work)?;
        let (dispatched, plan) = work.into_execution_parts(Some(binding_digest))?;
        let target = crate::physical_runtime::PhysicalWorkRecoveryTarget::WalArtifactInterval {
            segment: scope.segment(),
            generation: scope.generation(),
            offset: scope.append_offset(),
            byte_count: scope.append_byte_count(),
        };
        let prepared = self.prepare_effect_recovery(&dispatched, target, Some(binding_digest))?;
        let physical = self.media.artifact_tree().synchronize_scheduled_file(
            &artifact,
            strength,
            plan.backend_completion_binding()
                .backend_execution_binding(),
            BackendQueueExecutionAdaptation::None,
        );
        // A barrier that took effect made its WAL frames durable: the commit
        // point. What remains of this dispatch settles a committed effect.
        let settlement = match &physical {
            ScheduledArtifactTreePublicationEffectOutcome::Completed(_) => {
                Some(effect.cross_commit_point())
            }
            _ => {
                drop(effect);
                None
            }
        };
        let (outcome, recovery) = match physical {
            ScheduledArtifactTreePublicationEffectOutcome::Completed(completed) => {
                let physical = completed.physical().clone();
                let scheduler = execute_ready_queue_plan(plan, completed.queue());
                let recovery = scheduler_recovery(&scheduler);
                (
                    PhysicalExecutorOutcome::WalBarrierCompleted {
                        physical: crate::physical_runtime::work::CompletedPhysicalWalBarrier::new(
                            physical, artifact,
                        ),
                        scheduler,
                    },
                    recovery,
                )
            }
            ScheduledArtifactTreePublicationEffectOutcome::DeniedBeforeEffect(failure) => (
                PhysicalExecutorOutcome::DeniedBeforeEffect { failure },
                PhysicalEffectRecoveryObligation::Cleared,
            ),
            ScheduledArtifactTreePublicationEffectOutcome::Indeterminate(failure) => (
                PhysicalExecutorOutcome::WalBarrierIndeterminate(
                    crate::physical_runtime::work::IndeterminatePhysicalWalBarrier::new(
                        failure, artifact,
                    ),
                ),
                PhysicalEffectRecoveryObligation::Retained,
            ),
        };
        // Retiring a durable barrier's recovery record is that settlement:
        // refusing it would leave the committed frames looking unresolved.
        let recovery = match settlement {
            Some(settlement) => self.settle_committed(settlement, || {
                self.finish_effect_recovery(prepared, recovery)
            }),
            None => self.finish_effect_recovery(prepared, recovery),
        };
        Ok(PhysicalExecutorDispatch::new(dispatched, outcome, recovery))
    }
}
