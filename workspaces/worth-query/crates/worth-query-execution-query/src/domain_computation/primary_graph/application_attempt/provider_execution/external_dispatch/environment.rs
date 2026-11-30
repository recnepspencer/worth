//! Whether one committed effect may leave the environment that committed it.
//!
//! Every physical contact passes here, so no handle, worker or recovery can
//! send what a fork holds. The decision reads the branch that committed the
//! effect, never the caller's claim about where it runs.
use super::*;
use crate::domain_computation::primary_graph::WorthQueryCommittedDispatchOutboxObservation;
use worth_foundational::facade::{EnvironmentIsolation, OutboundDecision};
use worth_query_execution_runtime::facade::ports::ProductRuntimeInternalPort as _;
use worth_relational::facade::history::BranchId;

impl<Schema: ApplicationSchema> WorthQueryPrimaryGraphApplicationRuntime<Schema> {
    /// The decision on an effect committed on `owner`, asked for by work
    /// admitted on `acting`.
    fn outbound_decision(&self, acting: &BranchId, owner: &BranchId) -> OutboundDecision {
        let runtime = &self.runtime.product_runtime;
        let environment = |branch: &BranchId| runtime.environment_of_relational(&branch.0);
        let (acting, owner) = (environment(acting), environment(owner));
        EnvironmentIsolation::decide(
            &acting.map(|environment| environment.domain()),
            &owner.as_ref().map(|environment| environment.domain()),
            owner.map(|environment| environment.isolation()),
        )
    }

    /// An effect one environment committed may be sent for work in the same
    /// environment, when its isolation sends effects at all.
    pub(super) fn require_environment_dispatch(
        &self,
        acting: &BranchId,
        committed: &WorthQueryCommittedDispatchOutboxObservation,
    ) -> Result<(), WorthQueryExternalDispatchPreparationDenial> {
        let owner = &committed.commit_reference().branch_id;
        let decision = self.outbound_decision(acting, owner);
        if decision == OutboundDecision::Dispatch {
            return Ok(());
        }
        if matches!(
            decision,
            OutboundDecision::Capture | OutboundDecision::Block
        ) {
            self.runtime
                .primary_provider
                .release_contained_dispatch(committed.record().correlation());
        }
        Err(WorthQueryExternalDispatchPreparationDenial::EnvironmentIsolated(decision))
    }

    /// A completion answers only an effect its environment could have sent.
    pub fn require_dispatched_environment(
        &self,
        committed: &WorthQueryCommittedDispatchOutboxObservation,
    ) -> Result<(), OutboundDecision> {
        let owner = &committed.commit_reference().branch_id;
        match self.outbound_decision(owner, owner) {
            OutboundDecision::Dispatch => Ok(()),
            contained => Err(contained),
        }
    }
}
