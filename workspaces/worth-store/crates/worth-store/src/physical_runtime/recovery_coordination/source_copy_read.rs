use super::settlement::settle;
use super::{PhysicalRecoveryCoordination, PhysicalRecoveryFreshReopenDenialKind};
use crate::physical_runtime::work::{
    PhysicalEffectRecoveryObligation, PhysicalExecutorDispatch, PhysicalExecutorOutcome,
};
use crate::physical_runtime::PhysicalDispatchCompletion;
use worth_store_physical_backend::{
    AdmittedRecoveryFilesystemMedia, CompletedScheduledRecoveryReopenRead,
    RecoveryReopenReadOutcome,
};
use worth_store_physical_format::RecordFrameCoordinate;

impl PhysicalRecoveryCoordination {
    /// The recovery plan supplies one exact source frame, admitted as read work.
    pub fn execute_source_copy_read(
        &self,
        media: &AdmittedRecoveryFilesystemMedia,
        coordinate: RecordFrameCoordinate,
        maximum_bytes: u64,
    ) -> Result<CompletedScheduledRecoveryReopenRead, PhysicalRecoveryFreshReopenDenialKind> {
        if u64::from(coordinate.length()) > maximum_bytes {
            return Err(PhysicalRecoveryFreshReopenDenialKind::Submission);
        }
        let work = super::reopen::admission::admit(
            self,
            crate::physical_runtime::PhysicalWorkScope::one(coordinate),
        )?;
        let (dispatched, plan) = work
            .into_execution_parts(None)
            .map_err(PhysicalRecoveryFreshReopenDenialKind::PreEffect)?;
        match media.read_recovery_range_scheduled(coordinate, maximum_bytes, plan.binding()) {
            RecoveryReopenReadOutcome::Completed(completed) => {
                let completion = plan.complete(completed.queue());
                let posture = if matches!(completion, PhysicalDispatchCompletion::Bound) {
                    crate::physical_runtime::PhysicalWorkCompletionPosture::Bound
                } else {
                    crate::physical_runtime::PhysicalWorkCompletionPosture::Contradicted
                };
                settle(
                    self,
                    PhysicalExecutorDispatch::new(
                        dispatched,
                        PhysicalExecutorOutcome::ReadCompleted {
                            physical: completed.physical(),
                            bytes: completed.bytes().to_vec().into_boxed_slice(),
                            completion,
                        },
                        PhysicalEffectRecoveryObligation::Cleared,
                    ),
                );
                if posture != crate::physical_runtime::PhysicalWorkCompletionPosture::Bound {
                    return Err(PhysicalRecoveryFreshReopenDenialKind::SchedulerSettlement(
                        posture,
                    ));
                }
                Ok(completed)
            }
            RecoveryReopenReadOutcome::Denied(denied) => {
                let _completion = denied.queue().map(|queue| plan.complete(queue));
                settle(
                    self,
                    PhysicalExecutorDispatch::new(
                        dispatched,
                        PhysicalExecutorOutcome::DeniedBeforeEffect {
                            failure: denied.failure(),
                        },
                        PhysicalEffectRecoveryObligation::Cleared,
                    ),
                );
                Err(PhysicalRecoveryFreshReopenDenialKind::Media(
                    denied.failure(),
                ))
            }
        }
    }
}
