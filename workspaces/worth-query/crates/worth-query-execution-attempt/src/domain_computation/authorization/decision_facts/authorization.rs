use std::sync::Arc;

use worth_query_execution_lineage::facade::ResolvedReadingScope;
use worth_relational::facade::authorization::{
    RelationalAuthorizationObservationCounters, RelationalAuthorizationObservationEvidence,
    RelationalAuthorizationObservationFreshness,
};
use worth_runtime_bridge::facade::{
    BridgeAuthorizationDecisionEvidence, BridgeAuthorizationRuntime,
};

pub mod delegation;
pub mod durable_dependencies;
pub mod lineage_view;
pub use delegation::WorthQueryDelegationDecisionFact;
pub use delegation::WorthQueryDurableCapabilityLineage;
pub use durable_dependencies::WorthQueryDurableAuthorizationDependencies;
pub mod admitted_currentness;
pub mod delegation_activation;
pub mod source_support;
pub use delegation_activation::WorthQueryDelegationActivationDecisionFact;

#[derive(Clone)]
pub struct WorthQueryAuthorizationDecisionFact {
    session_identity:
        crate::domain_computation::provider_session::WorthQueryGraphWorkSessionIdentity,
    relational: Arc<RelationalAuthorizationObservationEvidence>,
    bridge: Arc<BridgeAuthorizationDecisionEvidence>,
    native_dependencies: Option<worth_relational::facade::authorization::RelationalAuthorizationDependencyWire>,
    recorded_actor: Option<Arc<crate::domain_computation::primary_graph::application_attempt::workflow_transition_program::WorkflowRecordedActorObservation>>,
    delegation: Option<Arc<WorthQueryDelegationDecisionFact>>,
    delegation_activation: Option<Arc<WorthQueryDelegationActivationDecisionFact>>,
    preparatory_relational_work: RelationalAuthorizationObservationCounters,
    reading_scope: Option<Arc<ResolvedReadingScope>>,
}

impl WorthQueryAuthorizationDecisionFact {
    pub fn from_capability_observation(
        execution: &worth_execution::ExecutionRequest<'_, '_>,
        _permit: crate::domain_computation::authorization::capability_observation::WorthQueryAuthorizationDecisionPermit,
        session_identity: crate::domain_computation::provider_session::WorthQueryGraphWorkSessionIdentity,
        runtime: &worth_relational::facade::runtime::RelationalRuntime,
        relational: RelationalAuthorizationObservationEvidence,
        bridge: BridgeAuthorizationDecisionEvidence,
        recorded_actor: Option<Arc<crate::domain_computation::primary_graph::application_attempt::workflow_transition_program::WorkflowRecordedActorObservation>>,
    ) -> Result<Self, worth_query_execution_runtime::facade::WorthQueryOperationAuthorizationDenial>
    {
        let dependencies = durable_dependencies::capture(execution, runtime, &relational)?;
        let mut decision = Self::mint(session_identity, relational, bridge);
        decision.native_dependencies = Some(dependencies);
        decision.recorded_actor = recorded_actor;
        Ok(decision)
    }

    pub fn from_conventional_observation(
        session_identity: crate::domain_computation::provider_session::WorthQueryGraphWorkSessionIdentity,
        requirement: &worth_query_installation::facade::WorthQueryInstalledAbilityRequirement,
        relational: RelationalAuthorizationObservationEvidence,
        bridge: BridgeAuthorizationDecisionEvidence,
    ) -> Result<Self, worth_query_execution_runtime::facade::WorthQueryOperationAuthorizationDenial>
    {
        use worth_query_execution_contracts::facade::{
            WorthQueryOperationAuthorizationDenialKind as Kind,
            WorthQueryOperationAuthorizationRefusalKind as Refusal,
        };
        use worth_query_execution_runtime::facade::WorthQueryOperationAuthorizationDenial as Denial;
        if !bridge.is_allowed() {
            return Err(Denial::new(
                Kind::Refused(Refusal::PermissionDenied),
                requirement.policy(),
            ));
        }
        if !bridge_matches(&relational, &bridge) {
            return Err(Denial::new(
                Kind::Refused(Refusal::InconsistentDecision),
                requirement.policy(),
            ));
        }
        Ok(Self::mint(session_identity, relational, bridge))
    }

    pub(in crate::domain_computation::authorization) fn admits_conventional_operation(
        &self,
        registry: &super::super::installed_policy::WorthQueryInstalledAuthorizationRegistry,
        requirement: &worth_query_installation::facade::WorthQueryInstalledAbilityRequirement,
        principal: worth_relational::facade::identity::EntityId,
        scope: worth_relational::facade::identity::EntityId,
        snapshot: Option<&worth_relational::facade::snapshots::SnapshotHandle>,
    ) -> bool {
        let Ok(policy) = registry.policy(requirement) else {
            return false;
        };
        self.bridge.correspondence() == policy.correspondence()
            && registry.bridge().retains(&self.bridge)
            && bridge_matches(&self.relational, &self.bridge)
            && self.relational.principal() == principal
            && self.relational.scope() == scope
            && Some(self.relational.snapshot()) == snapshot
    }

    pub fn with_reading_scope(mut self, scope: Arc<ResolvedReadingScope>) -> Self {
        self.reading_scope = Some(scope);
        self
    }

    pub fn resolved_reading_scope(&self) -> Option<&ResolvedReadingScope> {
        self.reading_scope.as_deref()
    }

    fn mint(
        session_identity: crate::domain_computation::provider_session::WorthQueryGraphWorkSessionIdentity,
        relational: RelationalAuthorizationObservationEvidence,
        bridge: BridgeAuthorizationDecisionEvidence,
    ) -> Self {
        Self {
            session_identity,
            relational: Arc::new(relational),
            bridge: Arc::new(bridge),
            native_dependencies: None,
            recorded_actor: None,
            delegation: None,
            delegation_activation: None,
            preparatory_relational_work: RelationalAuthorizationObservationCounters::default(),
            reading_scope: None,
        }
    }

    pub fn with_preparatory_relational_work(
        mut self,
        work: RelationalAuthorizationObservationCounters,
    ) -> Self {
        add_counters(&mut self.preparatory_relational_work, work);
        self
    }

    pub fn with_delegation(mut self, delegation: WorthQueryDelegationDecisionFact) -> Self {
        debug_assert!(delegation.belongs_to_session(self.session_identity));
        self.delegation = Some(Arc::new(delegation));
        self
    }

    pub fn attach_delegation_activation(
        &mut self,
        activation: WorthQueryDelegationActivationDecisionFact,
    ) -> Result<(), ()> {
        if self.delegation_activation.is_some()
            || !activation.belongs_to_session(self.session_identity)
        {
            return Err(());
        }
        self.delegation_activation = Some(Arc::new(activation));
        Ok(())
    }

    pub fn retain_delegation_activation_from(&mut self, prior: &Self) -> Result<(), ()> {
        if self.delegation_activation.is_some() {
            return Err(());
        }
        if let Some(activation) = &prior.delegation_activation {
            self.delegation_activation = Some(Arc::new(
                activation.retained_for_session(self.session_identity),
            ));
        }
        Ok(())
    }

    pub const fn session_identity(
        &self,
    ) -> crate::domain_computation::provider_session::WorthQueryGraphWorkSessionIdentity {
        self.session_identity
    }

    pub fn primary_identity(&self) -> [u8; 32] {
        self.recorded_actor
            .as_deref()
            .map_or(*self.relational.observation_identity().bytes(), |actor| {
                actor.combined_identity(self.relational.observation_identity().bytes())
            })
    }

    pub fn relational_counters(&self) -> RelationalAuthorizationObservationCounters {
        let mut counters = self.preparatory_relational_work;
        add_counters(&mut counters, self.relational.counters());
        if let Some(delegation) = &self.delegation {
            delegation.add_relational_counters(&mut counters);
        }
        if let Some(activation) = &self.delegation_activation {
            activation.add_relational_counters(&mut counters);
        }
        counters
    }

    pub fn signal_dependency_count(&self) -> usize {
        bridge_dependency_count(&self.bridge)
            + self
                .delegation
                .as_ref()
                .map_or(0, |delegation| delegation.signal_dependency_count())
            + self
                .delegation_activation
                .as_ref()
                .map_or(0, |activation| activation.signal_dependency_count())
    }

    pub fn bridge_is_retained(&self, bridge: &BridgeAuthorizationRuntime) -> bool {
        bridge.retains(&self.bridge)
            && bridge_matches(&self.relational, &self.bridge)
            && self
                .delegation
                .as_ref()
                .is_none_or(|delegation| delegation.bridge_is_retained(bridge))
            && self
                .delegation_activation
                .as_ref()
                .is_none_or(|activation| activation.bridge_is_retained(bridge))
    }

    pub fn remains_current_in(
        &self,
        execution: &worth_execution::ExecutionRequest<'_, '_>,
        runtime: &worth_relational::facade::runtime::RelationalRuntime,
        snapshot: &worth_relational::facade::snapshots::SnapshotHandle,
        bridge: &BridgeAuthorizationRuntime,
    ) -> Result<bool, worth_relational::facade::transactions::RelationalExecutionDenialCause> {
        let _scope = crate::domain_computation::primary_graph::application_attempt::consult_observation::ReadConsultScopeForTest::enter_for_test(crate::domain_computation::primary_graph::application_attempt::consult_observation::Door::Approval);
        if !self.bridge_is_retained(bridge)
            || !observation_is_current(execution, runtime, snapshot, &self.relational)?
        {
            return Ok(false);
        }
        if let Some(recorded) = &self.recorded_actor
            && !recorded.remains_current(execution, runtime, snapshot)?
        {
            return Ok(false);
        }
        if let Some(delegation) = &self.delegation
            && !delegation.remains_current_in(execution, runtime, snapshot, bridge)?
        {
            return Ok(false);
        }
        if let Some(activation) = &self.delegation_activation
            && !activation.remains_current_in(execution, runtime, snapshot, bridge)?
        {
            return Ok(false);
        }
        Ok(true)
    }

    pub fn remains_equal_in(
        &self,
        execution: &worth_execution::ExecutionRequest<'_, '_>,
        runtime: &worth_relational::facade::runtime::RelationalRuntime,
        snapshot: &worth_relational::facade::snapshots::SnapshotHandle,
    ) -> Result<bool, worth_relational::facade::transactions::RelationalExecutionDenialCause> {
        if !bridge_matches(&self.relational, &self.bridge)
            || !observation_is_current(execution, runtime, snapshot, &self.relational)?
        {
            return Ok(false);
        }
        if let Some(recorded) = &self.recorded_actor
            && !recorded.remains_current(execution, runtime, snapshot)?
        {
            return Ok(false);
        }
        if let Some(delegation) = &self.delegation
            && !delegation.remains_equal_in(execution, runtime, snapshot)?
        {
            return Ok(false);
        }
        if let Some(activation) = &self.delegation_activation
            && !activation.remains_equal_in(execution, runtime, snapshot)?
        {
            return Ok(false);
        }
        Ok(true)
    }

    pub fn has_same_lineage(&self, other: &Self) -> bool {
        match (&self.delegation, &other.delegation) {
            (Some(left), Some(right)) => left.has_same_lineage(right),
            (None, None) => true,
            (Some(_), None) | (None, Some(_)) => false,
        }
    }
}

pub(super) fn observation_is_current(
    execution: &worth_execution::ExecutionRequest<'_, '_>,
    runtime: &worth_relational::facade::runtime::RelationalRuntime,
    snapshot: &worth_relational::facade::snapshots::SnapshotHandle,
    observation: &RelationalAuthorizationObservationEvidence,
) -> Result<bool, worth_relational::facade::transactions::RelationalExecutionDenialCause> {
    match runtime.compare_authorization_observation(observation, snapshot.clone(), execution) {
        RelationalAuthorizationObservationFreshness::ExecutionStopped(cause) => Err(cause),
        RelationalAuthorizationObservationFreshness::Fresh => Ok(true),
        RelationalAuthorizationObservationFreshness::Stale => Ok(false),
    }
}

fn bridge_matches(
    relational: &RelationalAuthorizationObservationEvidence,
    bridge: &BridgeAuthorizationDecisionEvidence,
) -> bool {
    bridge.is_allowed() && bridge.dependency_identity() == relational.observation_identity().bytes()
}

fn bridge_dependency_count(evidence: &BridgeAuthorizationDecisionEvidence) -> usize {
    let counters = evidence.counters();
    counters.entities_depended_on
        + counters.relations_depended_on
        + counters.adjacency_lists_depended_on
        + counters.fields_depended_on
}

pub fn add_counters(
    total: &mut RelationalAuthorizationObservationCounters,
    counters: RelationalAuthorizationObservationCounters,
) {
    total.paths_evaluated += counters.paths_evaluated;
    total.adjacency_lists_read += counters.adjacency_lists_read;
    total.adjacency_edges_inspected += counters.adjacency_edges_inspected;
    total.adjacency_lengths_read += counters.adjacency_lengths_read;
    total.reachability_ranges_read += counters.reachability_ranges_read;
    total.reachability_entries_read += counters.reachability_entries_read;
    total.reachability_pairs_probed += counters.reachability_pairs_probed;
    total.reachability_fallbacks += counters.reachability_fallbacks;
    total.relation_records_inspected += counters.relation_records_inspected;
    total.entity_records_inspected += counters.entity_records_inspected;
    total.predicate_fields_inspected += counters.predicate_fields_inspected;
    total.relation_join_index_lookups += counters.relation_join_index_lookups;
    total.relation_join_candidates_inspected += counters.relation_join_candidates_inspected;
    total.maximum_frontier_width = total
        .maximum_frontier_width
        .max(counters.maximum_frontier_width);
}
