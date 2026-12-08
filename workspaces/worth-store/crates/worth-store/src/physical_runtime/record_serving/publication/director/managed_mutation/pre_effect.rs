use super::super::RecordPublicationDirector;
use super::indeterminate;
use crate::physical_runtime::{
    PhysicalMutationAttempt, PhysicalMutationIndeterminateStage,
    PhysicalMutationPreSealAdmissionDetail, PhysicalMutationProvenNoEffectCause,
    PhysicalMutationTerminalFact, PhysicalPreSealCancellationOutcome, PreparedPhysicalMutation,
};

impl RecordPublicationDirector {
    pub(super) fn pre_seal_denial(
        &self,
        attempt: &PhysicalMutationAttempt,
    ) -> Option<PhysicalMutationProvenNoEffectCause> {
        if let Some(stop) = attempt.original_request_stop() {
            return Some(match stop {
                worth_execution::MapKernelStop::DeadlineElapsed => {
                    PhysicalMutationProvenNoEffectCause::DeadlineElapsedBeforeGroupSeal
                }
                _ => PhysicalMutationProvenNoEffectCause::CancelledBeforeGroupSeal,
            });
        }
        if attempt.cancellation_requested() {
            return Some(PhysicalMutationProvenNoEffectCause::CancelledBeforeGroupSeal);
        }
        match self.deadline_elapsed(attempt) {
            Ok(true) => Some(PhysicalMutationProvenNoEffectCause::DeadlineElapsedBeforeGroupSeal),
            Err(()) => Some(PhysicalMutationProvenNoEffectCause::WorkerUnavailableBeforeGroupSeal),
            Ok(false) => None,
        }
    }

    /// A mutation deadline is a nonzero span measured from the group queue's
    /// origin tick, at which every member is admitted, so it has not elapsed
    /// before the group seals; only a released runtime refuses here.
    /// Certification may elapse a span for the next check to reach expiry.
    pub(super) fn deadline_elapsed(&self, attempt: &PhysicalMutationAttempt) -> Result<bool, ()> {
        let origin = crate::physical_runtime::PhysicalGroupQueueAdmissionTick::ORIGIN.get();
        #[cfg(feature = "certification-test-authority")]
        let origin = origin.saturating_add(
            self.roots
                .elapsed_deadline_span
                .swap(0, std::sync::atomic::Ordering::AcqRel),
        );
        self.roots
            .runtime
            .upgrade()
            .map(|_| attempt.deadline().signal_deadline().get() <= origin)
            .ok_or(())
    }

    pub(super) fn pre_effect_terminal(
        &self,
        prepared: PreparedPhysicalMutation,
        attempt: &PhysicalMutationAttempt,
        cause: PhysicalMutationProvenNoEffectCause,
    ) -> PhysicalMutationTerminalFact {
        self.pre_effect_terminal_with_admission_detail(prepared, attempt, cause, None)
    }

    pub(super) fn pre_effect_terminal_with_admission_detail(
        &self,
        prepared: PreparedPhysicalMutation,
        attempt: &PhysicalMutationAttempt,
        cause: PhysicalMutationProvenNoEffectCause,
        detail: Option<PhysicalMutationPreSealAdmissionDetail>,
    ) -> PhysicalMutationTerminalFact {
        match self.settle_prepared_before_group_seal(prepared, cause) {
            PhysicalPreSealCancellationOutcome::ProvenNoEffect(terminal) => {
                attempt.install_terminal(PhysicalMutationTerminalFact::ProvenNoEffect(
                    terminal.clone(),
                ));
                let terminal = match detail {
                    Some(detail) => terminal.with_admission_detail(detail),
                    None => terminal,
                };
                PhysicalMutationTerminalFact::ProvenNoEffect(terminal)
            }
            PhysicalPreSealCancellationOutcome::NotCancelled { .. } => {
                indeterminate(attempt, PhysicalMutationIndeterminateStage::WalAppend, 0)
            }
        }
    }
}
