use std::sync::Arc;

use crate::domain_computation::authorization::capability_registry::{
    WorthQueryCapabilityLineageBindings, WorthQueryInstalledCapabilityPlan,
};
use crate::domain_computation::provider_session::WorthQueryGraphWorkSessionIdentity;
use worth_query_declaration::facade::application_capability::ApplicationCapabilityDelegationRequestProjection;
use worth_query_execution_contracts::facade::{
    WorthQueryOperationAuthorizationDenialKind as Kind,
    WorthQueryOperationAuthorizationRefusalKind as Refusal,
};
use worth_query_execution_contracts::facade::WorthQueryOperationAuthorizationDenial as Denial;
use worth_relational::facade::identity::EntityId;
use worth_relational::facade::runtime::RelationalRuntime;
use worth_relational::facade::snapshots::SnapshotHandle;

use worth_relational::facade::authorization::{
    RelationalAuthorizationFieldComparison as Comparison,
    RelationalAuthorizationObservationCounters, RelationalAuthorizationObservationEvidence,
    RelationalAuthorizationObservationPlan, RelationalAuthorizationPathPlan,
    RelationalAuthorizationPredicate, RelationalAuthorizationRelatedEntityConstraint,
    RelationalAuthorizationTraversal,
};
use worth_runtime_bridge::facade::BridgeAuthorizationRuntime;

use super::{add_counters, observation_is_current};

/// ```compile_fail,E0624
/// use worth_query_execution_attempt::facade::domain_computation::authorization::decision_facts::WorthQueryDelegationActivationDecisionFact;
/// let _ = WorthQueryDelegationActivationDecisionFact::new;
/// ```
#[derive(Clone)]
pub struct WorthQueryDelegationActivationDecisionFact {
    session_identity:
        crate::domain_computation::provider_session::WorthQueryGraphWorkSessionIdentity,
    narrowing: Arc<RelationalAuthorizationObservationEvidence>,
    native_dependencies:
        worth_relational::facade::authorization::RelationalAuthorizationDependencyWire,
}

impl WorthQueryDelegationActivationDecisionFact {
    pub(super) fn retained_durable_dependencies(&self) -> &str {
        &self.native_dependencies
    }

    /// Observe the installed parent-narrowing rule at the exact activation snapshot.
    #[allow(clippy::too_many_arguments)]
    pub fn observe<'context, Schema, Scope, Context>(
        execution: &worth_execution::ExecutionRequest<'_, '_>,
        session: WorthQueryGraphWorkSessionIdentity,
        runtime: &RelationalRuntime,
        snapshot: &SnapshotHandle,
        installed: &WorthQueryInstalledCapabilityPlan,
        proposed: &ApplicationCapabilityDelegationRequestProjection<Schema, Scope, Context>,
        parent: EntityId,
        grantor: EntityId,
        activation_context: impl IntoIterator<
            Item = (&'context RelationalAuthorizationTraversal, EntityId),
        >,
    ) -> Result<Self, Denial> {
        let mut related = vec![RelationalAuthorizationRelatedEntityConstraint::new(
            0,
            installed.delegation().grantee_from_grant.clone(),
            grantor,
        )];
        related.extend(activation_context.into_iter().map(|(traversal, entity)| {
            RelationalAuthorizationRelatedEntityConstraint::new(0, traversal.clone(), entity)
        }));
        let subject = installed.contract().name();
        let lineage = installed.delegation().delegable_lineage(subject)?;
        let path =
            RelationalAuthorizationPathPlan::new([], predicates(installed, lineage, proposed))
                .with_related_entities(related);
        let plan = RelationalAuthorizationObservationPlan::try_new(
            snapshot.clone(),
            parent,
            parent,
            installed.grant_kind(),
            installed.grant_kind(),
            [path],
        )
        .map_err(|cause| Denial::invalid_authorization_plan(subject, cause))?;
        let evidence = runtime
            .observe_authorization(plan, execution)
            .map_err(|cause| Denial::relational_observation_rejected(subject, cause))?;
        let [path] = evidence.paths() else {
            return Err(Denial::new(
                Kind::Refused(Refusal::DelegationRejected),
                subject,
            ));
        };
        if !path.matched() || !path.exhaustive() || evidence.counters().maximum_frontier_width > 1 {
            return Err(Denial::new(
                Kind::Refused(Refusal::DelegationRejected),
                subject,
            ));
        }
        Self::new(execution, session, runtime, evidence)
    }

    fn new(
        execution: &worth_execution::ExecutionRequest<'_, '_>,
        session_identity: crate::domain_computation::provider_session::WorthQueryGraphWorkSessionIdentity,
        runtime: &worth_relational::facade::runtime::RelationalRuntime,
        narrowing: RelationalAuthorizationObservationEvidence,
    ) -> Result<Self, worth_query_execution_contracts::facade::WorthQueryOperationAuthorizationDenial>
    {
        let native_dependencies =
            super::durable_dependencies::capture(execution, runtime, &narrowing)?;
        Ok(Self {
            session_identity,
            narrowing: Arc::new(narrowing),
            native_dependencies,
        })
    }

    pub fn belongs_to_session(
        &self,
        session: crate::domain_computation::provider_session::WorthQueryGraphWorkSessionIdentity,
    ) -> bool {
        self.session_identity == session
    }

    pub(super) fn retained_for_session(
        &self,
        session_identity: crate::domain_computation::provider_session::WorthQueryGraphWorkSessionIdentity,
    ) -> Self {
        Self {
            session_identity,
            narrowing: Arc::clone(&self.narrowing),
            native_dependencies: self.native_dependencies.clone(),
        }
    }

    pub(super) fn add_relational_counters(
        &self,
        counters: &mut RelationalAuthorizationObservationCounters,
    ) {
        add_counters(counters, self.narrowing.counters());
    }

    pub(super) fn signal_dependency_count(&self) -> usize {
        0
    }

    pub(super) fn bridge_is_retained(&self, bridge: &BridgeAuthorizationRuntime) -> bool {
        let _ = bridge;
        true
    }

    pub(super) fn remains_current_in(
        &self,
        execution: &worth_execution::ExecutionRequest<'_, '_>,
        runtime: &worth_relational::facade::runtime::RelationalRuntime,
        snapshot: &worth_relational::facade::snapshots::SnapshotHandle,
        bridge: &BridgeAuthorizationRuntime,
    ) -> Result<bool, worth_relational::facade::transactions::RelationalExecutionDenialCause> {
        let _ = bridge;
        observation_is_current(execution, runtime, snapshot, &self.narrowing)
    }

    pub(super) fn remains_equal_in(
        &self,
        execution: &worth_execution::ExecutionRequest<'_, '_>,
        runtime: &worth_relational::facade::runtime::RelationalRuntime,
        snapshot: &worth_relational::facade::snapshots::SnapshotHandle,
    ) -> Result<bool, worth_relational::facade::transactions::RelationalExecutionDenialCause> {
        observation_is_current(execution, runtime, snapshot, &self.narrowing)
    }
}

fn predicates<Schema, Scope, Context>(
    installed: &WorthQueryInstalledCapabilityPlan,
    lineage: &WorthQueryCapabilityLineageBindings,
    proposed: &ApplicationCapabilityDelegationRequestProjection<Schema, Scope, Context>,
) -> Vec<RelationalAuthorizationPredicate> {
    let target = proposed.target();
    let mut predicates = vec![
        predicate(
            installed,
            &installed.delegation().action,
            Comparison::Equal,
            target.action(),
        ),
        predicate(
            installed,
            &installed.delegation().purpose,
            Comparison::Equal,
            target.purpose(),
        ),
        predicate(
            installed,
            &installed.delegation().active_status.0,
            Comparison::Equal,
            &installed.delegation().active_status.1,
        ),
        predicate(
            installed,
            &lineage.grant_workflow,
            Comparison::Equal,
            proposed.workflow().value(),
        ),
        predicate(
            installed,
            &lineage.remaining,
            Comparison::StrictlyGreater,
            proposed.remaining_delegations().value(),
        ),
    ];
    // The parent's window holds the child's on each closed side; an open
    // parent side holds every child bound.
    if let Some(not_before) = &installed.delegation().not_before {
        let child = proposed.not_before().value();
        predicates.push(predicate(installed, not_before, Comparison::AtMost, child));
    }
    if let Some(not_after) = &installed.delegation().not_after {
        let child = proposed.not_after().value();
        predicates.push(predicate(installed, not_after, Comparison::AtLeast, child));
    }
    if let (Some(field), Some(value)) = (&installed.delegation().disclosure, target.field_value()) {
        predicates.push(predicate(installed, field, Comparison::Equal, value));
    }
    if let (Some(field), Some(value)) =
        (&installed.delegation().magnitude, target.magnitude_value())
    {
        predicates.push(predicate(installed, field, Comparison::AtLeast, value));
    }
    predicates
}

fn predicate(
    installed: &WorthQueryInstalledCapabilityPlan,
    field: &worth_foundational::facade::AspectFieldLocator,
    comparison: Comparison,
    value: &worth_foundational::facade::AspectValue,
) -> RelationalAuthorizationPredicate {
    RelationalAuthorizationPredicate::compare(
        0,
        installed.grant_kind(),
        field.clone(),
        comparison,
        value.clone(),
    )
}
