use crate::physical_runtime::{
    PhysicalExecutorCommand, PhysicalWorkEffectFate, PhysicalWorkRecoveryDisposition,
};

use super::{
    super::{
        failure::{PhysicalWritebackFailureCause, PhysicalWritebackTransitionFailure},
        outcome::{
            PhysicalWritebackExecution, PhysicalWritebackInspectionRequired,
            PhysicalWritebackSettlement, RetryablePhysicalWriteback,
        },
    },
    AdmittedPhysicalWriteback, FrameWritebackPort,
};
use crate::physical_runtime::record_serving::residency::scheduled_writeback::{
    PhysicalScheduledWriteback, PhysicalScheduledWritebackAdmissionDenial,
};

impl FrameWritebackPort {
    pub(in crate::physical_runtime::record_serving) fn execute(
        &self,
        admitted: AdmittedPhysicalWriteback,
    ) -> Result<PhysicalWritebackExecution, PhysicalWritebackTransitionFailure> {
        let AdmittedPhysicalWriteback {
            work,
            claim,
            declaration,
            dirty,
        } = admitted;
        if let Err(denial) =
            PhysicalScheduledWriteback::validate(&claim, &declaration, work.intent())
        {
            return Err(PhysicalWritebackTransitionFailure::new(
                PhysicalWritebackFailureCause::WritebackAdmission(denial),
                dirty,
            ));
        }
        let arena_identity = claim.arena_identity(0);
        let claimed_frame = claim.frames()[0];
        if let Some(identity) = arena_identity
            && let Err(denial) = self
                .frame_ports
                .require_arena_frame_identity(claimed_frame, identity)
        {
            return Err(PhysicalWritebackTransitionFailure::new(
                PhysicalWritebackFailureCause::WritebackAdmission(
                    PhysicalScheduledWritebackAdmissionDenial::Residency(denial),
                ),
                dirty,
            ));
        }
        let command = PhysicalExecutorCommand::residency_writeback(work, claim, declaration);
        let outcome = match self.execution.execute_physical_work(command) {
            Ok(outcome) => outcome,
            Err(denial) => {
                return Err(PhysicalWritebackTransitionFailure::new(
                    PhysicalWritebackFailureCause::PreEffect(denial),
                    dirty,
                ))
            }
        };
        let (settled, completion) = outcome.into_residency_writeback_parts();
        let settlement = PhysicalWritebackSettlement::from_settled(&settled);
        if settled.retry_is_physically_safe() && completion.is_none() {
            self.frame_ports.observe_retryable_writeback();
            return Ok(PhysicalWritebackExecution::Retryable(Box::new(
                RetryablePhysicalWriteback::new(settled, settlement, dirty),
            )));
        }
        let settled_success = settlement.effect_fate() == PhysicalWorkEffectFate::WriteCompleted
            && settlement.recovery() != PhysicalWorkRecoveryDisposition::InspectionRequired;
        let identity_current = arena_identity.is_none_or(|identity| {
            self.frame_ports
                .require_arena_frame_identity(claimed_frame, identity)
                .is_ok()
        });
        let cleaned = if settled_success && identity_current {
            completion
                .map(|completion| {
                    completion
                        .publish_clean(self.frame_ports.writeback_clean_authority())
                        .is_ok()
                })
                .unwrap_or(false)
        } else {
            drop(completion);
            false
        };
        if cleaned {
            self.frame_ports.observe_exact_writeback_receipt();
            #[cfg(any(test, feature = "certification-test-authority"))]
            if let Some(id) = arena_identity {
                let r = id.range();
                crate::physical_runtime::barrier_trace::record_physical_barrier(
                    crate::physical_runtime::barrier_trace::PhysicalBarrierEvent::WritebackCompleted {
                        arena: r.arena().get(),
                        offset: r.offset(),
                        length: r.length(),
                        root_generation: id.generation().root_publication_generation(),
                        fence_seq: id.generation().extent_fence_seq(),
                    },
                );
            }
            drop(dirty.into_frame());
            return Ok(PhysicalWritebackExecution::Clean(settlement));
        }
        self.frame_ports.observe_writeback_inspection(
            settlement.effect_fate() == PhysicalWorkEffectFate::Indeterminate,
        );
        drop(dirty.into_frame());
        if let Some(runtime) = self.runtime.upgrade() {
            runtime.health.revoke();
        }
        Ok(PhysicalWritebackExecution::InspectionRequired(
            PhysicalWritebackInspectionRequired::new(settlement),
        ))
    }
}
