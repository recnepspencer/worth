//! Continue an actual original Native step through the current live receiver.
use super::*;
use crate::publication::{
    WorldHomeTransitionEffectDenial as Denial, WorldHomeTransitionEffectOutcome as Outcome,
};

impl<D, I, E, Ctx, T> RuntimeWorldPublicationPort<D, I, E, Ctx, T>
where
    D: Copy + Ord + std::fmt::Debug + Send + Sync + 'static,
    I: Copy + Ord + Send + Sync + 'static,
    E: Send + Sync + 'static,
    Ctx: Send + Sync + 'static,
    T: Copy + Ord + Send + Sync + 'static,
{
    /// Arm one exact current original before its continuation starts. The
    /// returned guard has no owner ports; Drop disarms this one interruption.
    pub fn arm_home_transition_effect_control_for_test(
        &self,
        request: &worth_execution::ExecutionRequest<'_, '_>,
        claim: &crate::recovery::WorldRecoveredUnpublishedEffects,
        mode: crate::publication::WorldHomeTransitionEffectInterruption,
    ) -> Result<crate::publication::WorldHomeTransitionEffectControlForTest, Denial> {
        self.service()
            .map_err(|_| Denial::Source(NoEffectCause::OwnerUnavailable))?
            .arm_home_transition_effect_control_for_test(request, claim, mode)
    }

    pub fn continue_home_transition_effect(
        &self,
        request: &worth_execution::ExecutionRequest<'_, '_>,
        plan: &worth_foundational::facade::HomeProgramTransitionPlanDescription,
        step: worth_foundational::facade::HomeProgramTransitionStepAssociation,
        original: &worth_foundational::facade::CompositeAttemptAssociation,
        admission: &worth_proof::AdmittedHomeProgramTransitionStep<
            worth_relational::facade::branch::RelationalBranchBasisAdmissionIdentity,
        >,
        claim: crate::recovery::WorldRecoveredUnpublishedEffects,
        staged_signal: &mut Option<worth_runtime_bridge::facade::BridgePreparedAuthoredSignalLeg>,
        cancellation: &RuntimeWorldCancellationToken,
        deadline: Option<RuntimeWorldInstant>,
    ) -> Outcome {
        match self.service() {
            Ok(owner) => owner.continue_home_transition_effect(
                request,
                plan,
                step,
                original,
                admission,
                claim,
                staged_signal,
                cancellation,
                deadline,
            ),
            Err(_) => Outcome::Refused {
                cause: Denial::Source(NoEffectCause::OwnerUnavailable),
                custody: claim,
            },
        }
    }
}
