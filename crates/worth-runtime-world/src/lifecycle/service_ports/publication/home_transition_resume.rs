//! The live receiver consumes a genuine current-Home recovered open claim.
use super::*;
use crate::publication::{
    WorldHomeTransitionOpenResumeDenial as Denial, WorldHomeTransitionOpenResumeRefused as Refused,
    WorldOpenedPublicationAttempt,
};

impl<D, I, E, Ctx, T> RuntimeWorldPublicationPort<D, I, E, Ctx, T>
where
    D: Copy + Ord + std::fmt::Debug + Send + Sync + 'static,
    I: Copy + Ord + Send + Sync + 'static,
    E: Send + Sync + 'static,
    Ctx: Send + Sync + 'static,
    T: Copy + Ord + Send + Sync + 'static,
{
    pub fn resume_home_transition_open(
        &self,
        execution: &worth_execution::ExecutionRequest<'_, '_>,
        plan: &worth_foundational::facade::HomeProgramTransitionPlanDescription,
        step: worth_foundational::facade::HomeProgramTransitionStepAssociation,
        original: &worth_foundational::facade::CompositeAttemptAssociation,
        admission: &worth_proof::AdmittedHomeProgramTransitionStep<
            worth_relational::facade::branch::RelationalBranchBasisAdmissionIdentity,
        >,
        claim: crate::recovery::WorldRecoveredUnpublishedEffects,
        change: crate::publication::CompositeComponentIntent,
        cancellation: &RuntimeWorldCancellationToken,
        deadline: Option<RuntimeWorldInstant>,
    ) -> Result<WorldOpenedPublicationAttempt, Refused> {
        match self.service() {
            Ok(owner) => owner.resume_home_transition_open(
                execution,
                plan,
                step,
                original,
                admission,
                claim,
                change,
                cancellation,
                deadline,
            ),
            Err(_) => Err(Refused {
                cause: Denial::Source(NoEffectCause::OwnerUnavailable),
                custody: claim,
            }),
        }
    }
}

impl RuntimeWorldPublicationPort<(), (), (), (), ()> {
    /// Rebuild the recorded authored definition at the original's Signal basis,
    /// before preparing its Native effect. An open that never recorded a leg
    /// leaves authored preparation to its original caller.
    pub fn prepare_readmitted_authored_signal_leg(
        &self,
        request: &worth_execution::ExecutionRequest<'_, '_>,
        open: &WorldOpenedPublicationAttempt,
    ) -> Result<
        Option<worth_runtime_bridge::facade::BridgePreparedAuthoredDefinitionPublication>,
        crate::lifecycle::WorldSignalLegDenial,
    > {
        use crate::lifecycle::{signal_services::RuntimeWorldSignalServices, WorldSignalLegDenial};
        let owner = self
            .service()
            .map_err(|_| WorldSignalLegDenial::BridgeUnavailable)?;
        if owner.owner_identity() != open.expected_head().owner_identity()
            || !owner
                .state
                .durable
                .as_ref()
                .is_some_and(|binding| std::sync::Arc::ptr_eq(binding, &open.original.binding))
        {
            return Err(WorldSignalLegDenial::ForeignOpen);
        }
        let Some(plan) = open.original.durable_custody.recorded_signal_leg() else {
            return Ok(None);
        };
        let RuntimeWorldSignalServices::Authored(attachment) = &owner.state.signal else {
            return Err(WorldSignalLegDenial::BridgeUnavailable);
        };
        let (_, prepared) = attachment.prepare_recorded_definition(
            request,
            plan.leg(),
            open.expected_head().basis().signal_basis(),
        )?;
        Ok(Some(prepared))
    }
}
