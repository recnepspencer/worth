//! Scope-bound wake addresses for capability decisions with pinned path entities.
use worth_execution::ExecutionRequest;
use worth_query_declaration::facade::application_capability::ApplicationCapabilityDelegationRule;
use worth_query_execution_lineage::facade::primary_graph::output_lineage::invalidation::fact_key::FactPostingKey;
use worth_relational::facade::{
    authorization::{
        RelationalAuthorizationPathPlan, RelationalAuthorizationTraversalDirection,
        RelationalAuthorizationTraversalMode,
    },
    identity::EntityId,
};

use super::{adjacency_direction, FootprintStop, PublicationTouchKeys, WakePolicyEvidence};
use crate::domain_computation::authorization::WorthQueryRetainedCapabilityAuthorization;

pub(super) fn include(
    execution: &ExecutionRequest<'_, '_>,
    keys: &mut PublicationTouchKeys,
    evidence: &WakePolicyEvidence<'_>,
    authorization: &WorthQueryRetainedCapabilityAuthorization,
) -> Result<bool, FootprintStop> {
    let Some(plan) = evidence
        .registry
        .capability_plan_by_identity(&authorization.installed_capability_identity())
    else {
        return Ok(false);
    };
    // Additional witnesses require their own scoped evidence.
    if authorization.supporting().is_some()
        || plan.elevation().is_some()
        || plan.delegation().rule != ApplicationCapabilityDelegationRule::Forbidden
        || plan.decision_rules().recorded_actor.is_some()
        || !plan.contract().target().resource_path().is_direct()
        || plan.request().related_relation.is_some()
    {
        return Ok(false);
    }
    // Re-admission uses the retained grant. Changes to a different grant's
    // fields cannot change this decision, even when both grants share a kind.
    let grant = authorization.grant();
    let direct = [evidence.principal, evidence.scope];
    let through_grant = [evidence.principal, grant, evidence.scope];
    for template in plan.paths() {
        let entities: &[_] = match (template.plan.traversals().len(), template.grant_ordinal) {
            (1, None) => &direct,
            (2, Some(1)) => &through_grant,
            _ => return Ok(false),
        };
        if !template.context_anchors.is_empty()
            || !include_pinned_path(execution, keys, &template.plan, entities)?
        {
            return Ok(false);
        }
    }
    let delegation = plan.delegation();
    let grantee = &delegation.grantee_from_grant;
    let parent = delegation.lineage.as_ref().map(|lineage| &lineage.parent);
    for link in std::iter::once(grantee).chain(parent) {
        keys.include_key(
            execution,
            FactPostingKey::Adjacency {
                kind: link.relation_kind(),
                anchor: grant,
                direction: adjacency_direction(link.direction()),
            },
        )?;
    }
    let request = plan.request();
    for field in [
        &request.field,
        &request.magnitude,
        &request.not_before,
        &request.not_after,
    ]
    .into_iter()
    .flatten()
    {
        keys.include_field(execution, grant, field)?;
    }
    Ok(true)
}

fn include_pinned_path(
    execution: &ExecutionRequest<'_, '_>,
    keys: &mut PublicationTouchKeys,
    path: &RelationalAuthorizationPathPlan,
    entities: &[EntityId],
) -> Result<bool, FootprintStop> {
    if path.materialization().is_some()
        || !path.entity_anchors().is_empty()
        || !path.related_entities().is_empty()
        || !path.exact_adjacencies().is_empty()
    {
        return Ok(false);
    }
    for &entity in entities {
        keys.include_key(execution, FactPostingKey::EntityLifecycle(entity))?;
    }
    for (step, pair) in path.traversals().iter().zip(entities.windows(2)) {
        if step.mode() != RelationalAuthorizationTraversalMode::Single {
            return Ok(false);
        }
        let (from, to) = match step.direction() {
            RelationalAuthorizationTraversalDirection::Forward => (pair[0], pair[1]),
            RelationalAuthorizationTraversalDirection::Reverse => (pair[1], pair[0]),
        };
        keys.include_key(
            execution,
            FactPostingKey::RelationMembership {
                kind: step.relation_kind(),
                from,
                to,
            },
        )?;
    }
    for predicate in path.predicates() {
        let Some(&entity) = entities.get(predicate.traversal_ordinal()) else {
            return Ok(false);
        };
        keys.include_field(execution, entity, predicate.field())?;
    }
    for constraint in path.field_constraints() {
        for operand in [constraint.left(), constraint.right()] {
            let Some(&entity) = entities.get(operand.traversal_ordinal()) else {
                return Ok(false);
            };
            keys.include_field(execution, entity, operand.field())?;
        }
    }
    Ok(true)
}
