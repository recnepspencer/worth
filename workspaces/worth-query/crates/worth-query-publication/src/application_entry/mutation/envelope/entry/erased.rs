//! Envelope entry mechanics shared across installed mutation bindings.
use super::*;
use crate::application_entry::{
    mutation::commit_binding::WorthQueryCommitExtension,
    WorthQueryPerformedMutationExecutionDenial as Failure,
};
use worth_execution::ExecutionRequest;
use worth_query_execution::facade::integration::WorthQueryProductRuntime;
use worth_query_execution::facade::primary_graph::{
    WorthQueryApplicationCommitOutcome, WorthQueryApplicationLandedCommit,
    WorthQueryOutputDemandDenial, WorthQueryOutputDemandDenialKind,
};

#[derive(Clone, Copy)]
pub(super) struct ErasedEditEntryCore {
    pub(super) ordinal: usize,
    binding: &'static str,
}

impl ErasedEditEntryCore {
    pub(super) fn new(ordinal: usize, binding: &'static str) -> Self {
        Self { ordinal, binding }
    }

    pub(super) fn refuse(self, cause: Failure) -> WorthQueryEditEnvelopeExecutionDenial {
        WorthQueryEditEnvelopeExecutionDenial::stage(self.ordinal, self.binding, cause)
    }

    pub(super) fn mutation_refusal(
        self,
        cause: WorthQueryApplicationRequestMutationDenial,
    ) -> WorthQueryEditEnvelopeExecutionDenial {
        WorthQueryEditEnvelopeExecutionDenial::stage(self.ordinal, self.binding, cause)
    }

    pub(super) fn require_action(self, contains_action: bool) -> Result<(), Failure> {
        if contains_action {
            Ok(())
        } else {
            Err(Failure::Mutation(
                WorthQueryApplicationRequestMutationDenial::ApplicationProgramRequired,
            ))
        }
    }

    pub(super) fn take_admission_denial(slot: &Mutex<Option<Failure>>) -> Option<Failure> {
        slot.lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
            .take()
    }

    pub(super) fn retain_admission_denial(
        self,
        slot: &Mutex<Option<Failure>>,
        cause: Failure,
    ) -> WorthQueryOutputDemandDenial {
        slot.lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
            .get_or_insert(cause);
        WorthQueryOutputDemandDenial::new(
            WorthQueryOutputDemandDenialKind::AuthoredStageRefused {
                ordinal: self.ordinal,
                binding: self.binding,
            },
            "authored stage admission",
        )
    }

    pub(super) fn capture_refusal(
        self,
        cause: WorthQueryOutputDemandDenial,
        slot: &Mutex<Option<Failure>>,
    ) -> WorthQueryEditEnvelopeExecutionDenial {
        match Self::take_admission_denial(slot) {
            Some(original) => self.refuse(original),
            None => WorthQueryEditEnvelopeExecutionDenial::stage(self.ordinal, self.binding, cause),
        }
    }

    pub(super) fn execution<'scope>(
        self,
        phase: &WorthQueryAdvancementPhase<'scope>,
        runtime: &WorthQueryProductRuntime,
    ) -> Result<ExecutionRequest<'scope, 'scope>, WorthQueryEditEnvelopeExecutionDenial> {
        phase
            .checked_execution_request_for(runtime)
            .map_err(|cause| {
                WorthQueryEditEnvelopeExecutionDenial::stage(self.ordinal, self.binding, cause)
            })
    }

    pub(super) fn prefix_extension(
        self,
        slot: &Mutex<Option<WorthQueryCommitExtension>>,
        intent: ApplicationEditIntentIdentity,
    ) -> Result<WorthQueryCommitExtension, WorthQueryEditEnvelopeExecutionDenial> {
        let mut extension = slot
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
            .ok_or_else(|| self.refuse(Failure::ForeignProgram))?;
        extension.envelope = Some(intent);
        Ok(extension)
    }

    #[inline(never)]
    pub(super) fn land_prefix(
        commit: WorthQueryApplicationCommitOutcome,
        brand: Arc<()>,
        retain_live: &mut dyn FnMut(&WorthQueryApplicationCommitReceipt),
    ) -> WorthQueryEditEnvelopeOutcome {
        match commit.landed() {
            Ok(WorthQueryApplicationLandedCommit::Recovered(receipt)) => {
                WorthQueryEditEnvelopeOutcome::RecoveredCommitted(receipt)
            }
            Ok(WorthQueryApplicationLandedCommit::Live { receipt }) => {
                retain_live(&receipt);
                WorthQueryEditEnvelopeOutcome::Committed(WorthQueryEditEnvelopeReceipt {
                    receipt,
                    stage_count: 0,
                    brand,
                })
            }
            Err(outcome) => WorthQueryEditEnvelopeOutcome::Uncommitted(outcome),
        }
    }
}
