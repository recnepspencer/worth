use crate::domain_computation::primary_graph::application_attempt::fact::payload::FactSequence;
use worth_foundational::facade::{AspectFieldLocator, AspectValue};
use worth_relational::facade::identity::{EntityId, KindId};

use super::{WorthQueryApplicationAdjacencyDirection, WorthQueryApplicationObservedFact};

#[cfg(test)]
mod tests;

#[derive(Clone, Copy)]
pub(super) enum WorthQueryExpectedLifecycleRelation {
    Absent,
    Present(EntityId),
}

pub(super) struct WorthQueryElevationLifecycleFactExpectation<'a> {
    pub(super) elevation: EntityId,
    pub(super) review: EntityId,
    pub(super) resource: EntityId,
    pub(super) requester: EntityId,
    pub(super) approver: WorthQueryExpectedLifecycleRelation,
    pub(super) grant: EntityId,
    pub(super) reviewer: WorthQueryExpectedLifecycleRelation,
    pub(super) elevation_identity: (&'a AspectFieldLocator, &'a AspectValue),
    pub(super) reason: (&'a AspectFieldLocator, &'a AspectValue),
    pub(super) status: (&'a AspectFieldLocator, &'a AspectValue),
    pub(super) not_before: (&'a AspectFieldLocator, &'a AspectValue),
    pub(super) not_after: (&'a AspectFieldLocator, &'a AspectValue),
    pub(super) review_identity: (&'a AspectFieldLocator, &'a AspectValue),
    pub(super) review_type: (&'a AspectFieldLocator, &'a AspectValue),
    pub(super) review_status: (&'a AspectFieldLocator, &'a AspectValue),
    pub(super) absent_fields: &'a [(EntityId, &'a AspectFieldLocator)],
    pub(super) requester_relation: KindId,
    pub(super) approver_relation: KindId,
    pub(super) grant_relation: KindId,
    pub(super) resource_relation: Option<KindId>,
    pub(super) review_relation: KindId,
    pub(super) review_scope_relation: KindId,
    pub(super) reviewer_relation: KindId,
}

/// The coordinates and facts that change between approval, close, and review.
pub(super) struct LifecycleFactSelection<'a> {
    pub(super) elevation: EntityId,
    pub(super) review: EntityId,
    pub(super) approver: WorthQueryExpectedLifecycleRelation,
    pub(super) status: &'a AspectValue,
    pub(super) absent_fields: &'a [(EntityId, &'a AspectFieldLocator)],
    pub(super) approver_relation: KindId,
    pub(super) reviewer_relation: KindId,
}

impl<'a> WorthQueryElevationLifecycleFactExpectation<'a> {
    pub(super) fn for_request(
        requested: &'a crate::domain_computation::authorization::WorthQueryElevationRequestBinding,
        selection: LifecycleFactSelection<'a>,
    ) -> Self {
        Self {
            elevation: selection.elevation,
            review: selection.review,
            resource: requested.resource(),
            requester: requested.requester(),
            approver: selection.approver,
            grant: requested.grant(),
            reviewer: WorthQueryExpectedLifecycleRelation::Absent,
            elevation_identity: (
                requested.elevation_identity_field(),
                requested.elevation_identity(),
            ),
            reason: (requested.reason_field(), requested.reason()),
            status: (requested.status_field(), selection.status),
            not_before: (requested.not_before_field(), requested.issued_at()),
            not_after: (requested.not_after_field(), requested.expires_at()),
            review_identity: (
                requested.review_identity_field(),
                requested.review_identity(),
            ),
            review_type: (requested.review_type_field(), requested.review_type()),
            review_status: (
                requested.review_status_field(),
                requested.review_required_status(),
            ),
            absent_fields: selection.absent_fields,
            requester_relation: requested.requester_relation(),
            approver_relation: selection.approver_relation,
            grant_relation: requested.grant_relation(),
            resource_relation: requested.resource_relation(),
            review_relation: requested.review_relation(),
            review_scope_relation: requested.review_scope_relation(),
            reviewer_relation: selection.reviewer_relation,
        }
    }
}

pub(super) fn lifecycle_facts_are_exact(
    facts: &(impl FactSequence + ?Sized),
    expected: WorthQueryElevationLifecycleFactExpectation<'_>,
) -> bool {
    let fields = [
        (expected.elevation, expected.elevation_identity),
        (expected.elevation, expected.reason),
        (expected.elevation, expected.status),
        (expected.elevation, expected.not_before),
        (expected.elevation, expected.not_after),
        (expected.review, expected.review_identity),
        (expected.review, expected.review_type),
        (expected.review, expected.review_status),
    ];
    let Some(presence_guards) = exact_lifecycle_presence_guards(facts, expected.absent_fields)
    else {
        return false;
    };
    facts.len().checked_sub(presence_guards)
        == Some(
            14 + usize::from(expected.resource_relation.is_some()) + expected.absent_fields.len(),
        )
        && fields
            .into_iter()
            .all(|(entity, (locator, value))| exact_field(facts, entity, locator, value))
        && expected
            .absent_fields
            .iter()
            .all(|(entity, locator)| exact_absent_field(facts, *entity, locator))
        && exact_relation_set(
            facts,
            expected.requester_relation,
            expected.elevation,
            WorthQueryApplicationAdjacencyDirection::Incoming,
            WorthQueryExpectedLifecycleRelation::Present(expected.requester),
        )
        && exact_relation_set(
            facts,
            expected.approver_relation,
            expected.elevation,
            WorthQueryApplicationAdjacencyDirection::Incoming,
            expected.approver,
        )
        && exact_relation_set(
            facts,
            expected.grant_relation,
            expected.elevation,
            WorthQueryApplicationAdjacencyDirection::Outgoing,
            WorthQueryExpectedLifecycleRelation::Present(expected.grant),
        )
        && expected.resource_relation.is_none_or(|relation| {
            exact_relation_set(
                facts,
                relation,
                expected.elevation,
                WorthQueryApplicationAdjacencyDirection::Outgoing,
                WorthQueryExpectedLifecycleRelation::Present(expected.resource),
            )
        })
        && exact_relation_set(
            facts,
            expected.review_relation,
            expected.elevation,
            WorthQueryApplicationAdjacencyDirection::Outgoing,
            WorthQueryExpectedLifecycleRelation::Present(expected.review),
        )
        && exact_relation_set(
            facts,
            expected.review_scope_relation,
            expected.review,
            WorthQueryApplicationAdjacencyDirection::Outgoing,
            WorthQueryExpectedLifecycleRelation::Present(expected.resource),
        )
        && exact_relation_set(
            facts,
            expected.reviewer_relation,
            expected.review,
            WorthQueryApplicationAdjacencyDirection::Incoming,
            expected.reviewer,
        )
}

/// Projected optional writes retain an independent aspect-presence predicate.
/// Keep it in the completed facts; only the exact absent lifecycle field may
/// justify that guard, and an absent field already establishes a present aspect.
fn exact_lifecycle_presence_guards(
    facts: &(impl FactSequence + ?Sized),
    absent_fields: &[(EntityId, &AspectFieldLocator)],
) -> Option<usize> {
    let mut guards = 0;
    for fact in facts.iter() {
        let WorthQueryApplicationObservedFact::AspectPresence {
            entity_id,
            kind,
            aspect,
            present,
        } = fact
        else {
            continue;
        };
        if !present
            || facts
                .iter()
                .filter(|fact| {
                    matches!(fact,
                        WorthQueryApplicationObservedFact::AspectPresence {
                            entity_id: other, aspect: other_aspect, ..
                        } if other == entity_id && other_aspect == aspect
                    )
                })
                .count()
                != 1
            || !facts.iter().any(|fact| {
                matches!(fact,
                    WorthQueryApplicationObservedFact::AbsentField {
                        entity_id: absent_entity, kind: absent_kind, locator,
                    } if absent_entity == entity_id && absent_kind == kind
                        && locator.aspect().aspect_key() == aspect
                        && absent_fields.iter().any(|(expected_entity, expected_locator)|
                            expected_entity == entity_id && *expected_locator == locator)
                )
            })
        {
            return None;
        }
        guards += 1;
    }
    Some(guards)
}

fn exact_absent_field(
    facts: &(impl FactSequence + ?Sized),
    entity: EntityId,
    locator: &AspectFieldLocator,
) -> bool {
    facts
        .iter()
        .filter(|fact| {
            matches!(fact, WorthQueryApplicationObservedFact::AbsentField {
                entity_id,
                locator: observed_locator,
                ..
            } if *entity_id == entity && observed_locator == locator)
        })
        .count()
        == 1
}

fn exact_relation_set(
    facts: &(impl FactSequence + ?Sized),
    kind: KindId,
    anchor: EntityId,
    direction: WorthQueryApplicationAdjacencyDirection,
    expected: WorthQueryExpectedLifecycleRelation,
) -> bool {
    facts
        .iter()
        .filter(|fact| {
            matches!(
                fact,
                WorthQueryApplicationObservedFact::Adjacency {
                    relation_kind,
                    anchor: observed_anchor,
                    direction: observed_direction,
                    relations,
                    ..
                } if *relation_kind == kind
                    && *observed_anchor == anchor
                    && *observed_direction == direction
                    && relation_set_matches(relations, anchor, direction, expected)
            )
        })
        .count()
        == 1
}

fn exact_field(
    facts: &(impl FactSequence + ?Sized),
    entity: EntityId,
    locator: &AspectFieldLocator,
    value: &AspectValue,
) -> bool {
    facts
        .iter()
        .filter(|fact| {
            matches!(
                fact,
                WorthQueryApplicationObservedFact::Field {
                    entity_id,
                    locator: observed_locator,
                    value: observed_value,
                    ..
                } if *entity_id == entity && observed_locator == locator && observed_value == value
            )
        })
        .count()
        == 1
}

fn relation_set_matches(
    relations: &[super::fact::WorthQueryApplicationObservedRelation],
    anchor: EntityId,
    direction: WorthQueryApplicationAdjacencyDirection,
    expected: WorthQueryExpectedLifecycleRelation,
) -> bool {
    match expected {
        WorthQueryExpectedLifecycleRelation::Absent => relations.is_empty(),
        WorthQueryExpectedLifecycleRelation::Present(endpoint) => {
            relations.len() == 1
                && relations.iter().all(|relation| match direction {
                    WorthQueryApplicationAdjacencyDirection::Incoming => {
                        relation.from == endpoint && relation.to == anchor
                    }
                    WorthQueryApplicationAdjacencyDirection::Outgoing => {
                        relation.from == anchor && relation.to == endpoint
                    }
                })
        }
    }
}
