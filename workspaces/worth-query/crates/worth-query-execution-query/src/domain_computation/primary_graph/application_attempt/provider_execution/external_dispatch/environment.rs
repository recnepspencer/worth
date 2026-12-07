//! Whether one committed effect may leave the environment that committed it.
//!
//! Every physical contact passes here, so no handle, worker or recovery can
//! send what a fork holds. The decision reads the branch that committed the
//! effect, never the caller's claim about where it runs. A scoped fork sends a
//! class only while its recorded scope admits it and its forker still holds the
//! class's authority, judged at the contact itself.
use super::*;
use crate::domain_computation::execution_runtime::product_world::GovernedEnvironment;
use crate::domain_computation::primary_graph::WorthQueryCommittedDispatchOutboxObservation;
use worth_foundational::facade::{EnvironmentIsolation, OutboundDecision, OutboundPosture};
use worth_query_admission::facade::authenticated_principal::WorthQueryRequestScope;
use worth_relational::facade::history::BranchId;

/// The durable containment decision for an effect of this class.
fn outbound_decision(
    acting: Option<&GovernedEnvironment>,
    owner: Option<&GovernedEnvironment>,
    effect: &str,
) -> OutboundDecision {
    EnvironmentIsolation::decide(
        &acting.map(GovernedEnvironment::domain),
        &owner.map(GovernedEnvironment::domain),
        owner.map(GovernedEnvironment::isolation),
        owner.is_some_and(|owner| owner.effects().admits(effect)),
    )
}

impl<Schema: ApplicationSchema> WorthQueryPrimaryGraphApplicationRuntime<Schema> {
    /// Check a scoped fork's forker against current production authority.
    fn permits_scoped_contact(
        &self,
        owner: Option<&GovernedEnvironment>,
        effect: &str,
        phase: &WorthQueryAdvancementPhase<'_>,
        request: &WorthQueryRequestScope,
    ) -> bool {
        let Some(owner) =
            owner.filter(|owner| owner.isolation().outbound() == OutboundPosture::Scoped)
        else {
            return true;
        };
        owner
            .forkers()
            .first()
            .zip(self.scoped_effect_authority.get())
            .is_some_and(|(forker, authority)| {
                authority.permits(self, phase, request, forker, effect)
            })
    }

    /// An effect one environment committed may be sent for work in the same
    /// environment, when its isolation sends effects of its class at all.
    pub(super) fn require_environment_dispatch(
        &self,
        acting: &BranchId,
        committed: &WorthQueryCommittedDispatchOutboxObservation,
        phase: &WorthQueryAdvancementPhase<'_>,
        request: &WorthQueryRequestScope,
    ) -> Result<(), WorthQueryExternalDispatchPreparationDenial> {
        let runtime = &self.product_runtime;
        let acting = runtime.environment_of_relational(&acting.0);
        let owner = runtime.environment_of_relational(&committed.commit_reference().branch_id.0);
        let effect = committed.record().effect();
        let decision = outbound_decision(acting.as_deref(), owner.as_deref(), effect);
        if decision == OutboundDecision::Dispatch {
            // The grant can change after contact. A refusal here preserves
            // custody so that an earlier send can still settle.
            return self
                .permits_scoped_contact(owner.as_deref(), effect, phase, request)
                .then_some(())
                .ok_or(
                    WorthQueryExternalDispatchPreparationDenial::EnvironmentIsolated(
                        OutboundDecision::EffectQuarantinedByForkPolicy,
                    ),
                );
        }
        if matches!(
            decision,
            OutboundDecision::Capture
                | OutboundDecision::Block
                | OutboundDecision::EffectQuarantinedByForkPolicy
        ) {
            self.primary_provider
                .release_contained_dispatch(committed.record().correlation());
        }
        Err(WorthQueryExternalDispatchPreparationDenial::EnvironmentIsolated(decision))
    }

    /// A completion answers only an effect its environment could have sent.
    pub fn require_dispatched_environment(
        &self,
        committed: &WorthQueryCommittedDispatchOutboxObservation,
    ) -> Result<(), OutboundDecision> {
        let owner = self
            .product_runtime
            .environment_of_relational(&committed.commit_reference().branch_id.0);
        let effect = committed.record().effect();
        match outbound_decision(owner.as_deref(), owner.as_deref(), effect) {
            OutboundDecision::Dispatch => Ok(()),
            contained => Err(contained),
        }
    }
}
