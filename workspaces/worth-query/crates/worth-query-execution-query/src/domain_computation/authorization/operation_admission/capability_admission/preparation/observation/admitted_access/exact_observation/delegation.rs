//! Atomic delegation resolution and exact parent-support observation.

use crate::domain_computation::authorization::delegation_admission::WorthQueryCapabilityObservationPosture;
use crate::domain_computation::authorization::fork_ceiling::GovernedCapabilityObservation;
use std::sync::Arc;
use worth_query_execution_contracts::facade::WorthQueryOperationAuthorizationRefusalKind as AuthorizationRefusal;

use crate::domain_computation::authorization::decision_facts::WorthQueryDelegationActivationDecisionFact;
use worth_query_declaration::facade::application_capability::ApplicationCapabilityDelegationRequestProjection;
use worth_query_installation::facade::{
    ApplicationSchema, WorthQueryInstalledApplicationCapability,
};
use worth_relational::facade::authorization::RelationalAuthorizationTraversal;
use worth_relational::facade::identity::EntityId;

use super::WorthQueryExactCapabilityObservation;
use crate::domain_computation::authorization::capability_binding_lowering::relation;
use crate::domain_computation::authorization::capability_registry::WorthQueryInstalledCapabilityPlan;
use crate::domain_computation::authorization::retained_capability_request::WorthQueryRetainedCapabilityRequest;
use crate::domain_computation::authorization::WorthQueryRetainedCapabilitySupport;
use worth_query_execution_contracts::facade::WorthQueryOperationAuthorizationDenialKind;
use worth_query_execution_runtime::facade::WorthQueryOperationAuthorizationDenial;

pub struct WorthQueryDelegationResolvedRequest {
    parent: EntityId,
    grantor: EntityId,
    grantee: EntityId,
    resource: EntityId,
    related: Option<EntityId>,
    activation_context: Vec<WorthQueryResolvedActivationContext>,
}

struct WorthQueryResolvedActivationContext {
    traversal: RelationalAuthorizationTraversal,
    entity: EntityId,
}

impl WorthQueryDelegationResolvedRequest {
    pub const fn parent(&self) -> EntityId {
        self.parent
    }

    pub const fn grantor(&self) -> EntityId {
        self.grantor
    }

    pub const fn grantee(&self) -> EntityId {
        self.grantee
    }

    pub const fn resource(&self) -> EntityId {
        self.resource
    }

    pub const fn related(&self) -> Option<EntityId> {
        self.related
    }

    pub fn activation_context(
        &self,
    ) -> impl Iterator<Item = (worth_relational::facade::identity::KindId, EntityId)> + '_ {
        self.activation_context
            .iter()
            .map(|context| (context.traversal.relation_kind(), context.entity))
    }
}

impl<Schema> WorthQueryExactCapabilityObservation<'_, Schema>
where
    Schema: ApplicationSchema,
{
    /// Resolves stable proposal identity for an already-committed retry. This
    /// never supplies parent-currentness or narrowing evidence for a new effect.
    pub fn resolve_delegation_replay_target<
        TargetCapability,
        TargetOperation,
        TargetInput,
        Scope,
        Context,
    >(
        &self,
        execution: &worth_execution::ExecutionRequest<'_, '_>,
        target_capability: &WorthQueryInstalledApplicationCapability<
            Schema,
            TargetCapability,
            TargetOperation,
            TargetInput,
        >,
        proposed: &ApplicationCapabilityDelegationRequestProjection<Schema, Scope, Context>,
    ) -> Result<WorthQueryDelegationResolvedRequest, WorthQueryOperationAuthorizationDenial> {
        let installed = self
            .runtime
            .runtime
            .authorization
            .capability_plan(target_capability)
            .ok_or_else(|| stale(target_capability.contract().name()))?;
        let target = self.resolve_request(execution, proposed.target())?;
        let parent = self.resolve_selector(execution, proposed.parent())?;
        let grantee = self.resolve_selector(execution, proposed.grantee())?;
        if parent.entity_kind() != installed.grant_kind()
            || grantee.entity_kind() != installed.principal_kind()
        {
            return Err(rejected(installed));
        }
        let activation_context = self.resolve_activation_context(execution, installed, proposed)?;
        let grant_resource = match target_capability
            .contract()
            .target()
            .resource_path()
            .root_slot()
        {
            Some(slot) => target
                .context_entity(slot)
                .ok_or_else(|| rejected(installed))?,
            None => target.resource_entity_id(),
        };
        Ok(WorthQueryDelegationResolvedRequest {
            parent: parent.entity_id(),
            grantor: self.principal,
            grantee: grantee.entity_id(),
            resource: grant_resource,
            related: target.related(),
            activation_context,
        })
    }

    pub fn authorize_delegation_support<
        TargetCapability,
        TargetOperation,
        TargetInput,
        Scope,
        Context,
    >(
        &self,
execution: &worth_execution::ExecutionRequest<'_, '_>,
        target_capability: &WorthQueryInstalledApplicationCapability<
            Schema,
            TargetCapability,
            TargetOperation,
            TargetInput,
        >,
        proposed: &ApplicationCapabilityDelegationRequestProjection<Schema, Scope, Context>,
    ) -> Result<crate::domain_computation::authorization::delegation_progression::support::WorthQueryObservedDelegationSupport, WorthQueryOperationAuthorizationDenial>{
        let installed = self
            .runtime
            .runtime
            .authorization
            .capability_plan(target_capability)
            .ok_or_else(|| stale(target_capability.contract().name()))?;
        let sample = self.runtime.sample_capability_time(installed)?;
        let target = self.resolve_request(execution, proposed.target())?;
        let parent = self.resolve_selector(execution, proposed.parent())?;
        let grantee = self.resolve_selector(execution, proposed.grantee())?;
        if parent.entity_kind() != installed.grant_kind()
            || grantee.entity_kind() != installed.principal_kind()
        {
            return Err(rejected(installed));
        }
        let activation_context = self.resolve_activation_context(execution, installed, proposed)?;
        let retained = WorthQueryRetainedCapabilityRequest::capture(
            *target_capability.identity().bytes(),
            self.principal,
            proposed.target(),
            &target,
        );
        let grant_resource = match target_capability
            .contract()
            .target()
            .resource_path()
            .root_slot()
        {
            Some(slot) => target
                .context_entity(slot)
                .ok_or_else(|| rejected(installed))?,
            None => target.resource_entity_id(),
        };
        let resolved = WorthQueryDelegationResolvedRequest {
            parent: parent.entity_id(),
            grantor: self.principal,
            grantee: grantee.entity_id(),
            resource: grant_resource,
            related: target.related(),
            activation_context,
        };
        let observation = self.bind_capability_observation(installed, &retained, &sample)?;
        let (mut decision, expiry) = observation
            .observe_governed_capability(
                execution,
                self.runtime,
                WorthQueryCapabilityObservationPosture::Active,
                Some(resolved.parent),
                None,
            )?
            .into_refresh_for_grant(resolved.parent)
            .map_err(|()| rejected(installed))?;
        let activation = WorthQueryDelegationActivationDecisionFact::observe(
            execution,
            self.session,
            self.relational,
            &self.snapshot,
            installed,
            proposed,
            resolved.parent,
            resolved.grantor,
            resolved
                .activation_context
                .iter()
                .map(|context| (&context.traversal, context.entity)),
        )?;
        decision
            .attach_delegation_activation(activation)
            .map_err(|()| inconsistent(installed.contract().name()))?;
        let supporting = WorthQueryRetainedCapabilitySupport::active(
            decision,
            Arc::clone(installed.capability_authority_identity()),
            resolved.parent,
            retained,
            sample,
            expiry,
        );
        Ok(crate::domain_computation::authorization::delegation_progression::support::WorthQueryObservedDelegationSupport::new(resolved, supporting))
    }

    fn resolve_activation_context<Scope, Context>(
        &self,
        execution: &worth_execution::ExecutionRequest<'_, '_>,
        installed: &WorthQueryInstalledCapabilityPlan,
        proposed: &ApplicationCapabilityDelegationRequestProjection<Schema, Scope, Context>,
    ) -> Result<Vec<WorthQueryResolvedActivationContext>, WorthQueryOperationAuthorizationDenial>
    {
        let expected = installed
            .delegation()
            .activation
            .as_ref()
            .ok_or_else(|| rejected(installed))?
            .context_relations
            .as_slice();
        if proposed.activation_context().len() != expected.len() {
            return Err(rejected(installed));
        }
        let mut resolved = Vec::with_capacity(expected.len());
        let mut relation_kinds = std::collections::BTreeSet::new();
        for selected in proposed.activation_context() {
            let traversal = relation(
                self.layout,
                selected.relation(),
                worth_relational::facade::authorization::RelationalAuthorizationTraversalDirection::Forward,
            )?;
            if traversal.from_kind() != installed.grant_kind()
                || !expected.iter().any(|candidate| candidate == &traversal)
                || !relation_kinds.insert(traversal.relation_kind())
            {
                return Err(rejected(installed));
            }
            let entity = self.resolve_selector(execution, selected.selector())?;
            if entity.entity_kind() != traversal.to_kind() {
                return Err(rejected(installed));
            }
            resolved.push(WorthQueryResolvedActivationContext {
                traversal,
                entity: entity.entity_id(),
            });
        }
        resolved.sort_by_key(|context| context.traversal.relation_kind());
        Ok(resolved)
    }
}

fn rejected(
    installed: &WorthQueryInstalledCapabilityPlan,
) -> WorthQueryOperationAuthorizationDenial {
    WorthQueryOperationAuthorizationDenial::new(
        WorthQueryOperationAuthorizationDenialKind::Refused(
            AuthorizationRefusal::DelegationRejected,
        ),
        installed.contract().name(),
    )
}

fn stale(subject: impl Into<String>) -> WorthQueryOperationAuthorizationDenial {
    WorthQueryOperationAuthorizationDenial::new(
        WorthQueryOperationAuthorizationDenialKind::Refused(
            AuthorizationRefusal::StaleAuthorization,
        ),
        subject,
    )
}

fn inconsistent(subject: impl Into<String>) -> WorthQueryOperationAuthorizationDenial {
    WorthQueryOperationAuthorizationDenial::new(
        WorthQueryOperationAuthorizationDenialKind::Refused(
            AuthorizationRefusal::InconsistentDecision,
        ),
        subject,
    )
}
