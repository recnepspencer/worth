//! Observes one decision fact at a snapshot: the observation seal makes, and
//! the one a partitioned computation makes of the facts it retained.

pub mod basis;
#[cfg(test)]
mod managed_source;
mod relation_coherence;
use basis::FactObservationBasis as Basis;
use worth_relational::facade::runtime::{ProjectionAspectScope, RelationalRuntime};
use worth_relational::facade::snapshots::SnapshotHandle;
use worth_relational::facade::storage::RecordLifecycleState;

use super::super::fact::{
    observe_adjacency, WorthQueryApplicationFactKey, WorthQueryApplicationObservedFact,
};
use super::denial::denial;
use crate::domain_computation::primary_graph::schema_layout::WorthQueryPrimaryGraphLayout;
use crate::domain_computation::primary_graph::{
    WorthQueryApplicationAttemptDenial, WorthQueryApplicationAttemptDenialKind,
};

/// The most work observing `key` can take, in the relational work units its
/// read is bounded by, or `None` when nothing bounds it. An entity or a field
/// is one record read, and an adjacency reads at most its declared units and
/// its anchor's list. A relation scans its source's whole outgoing
/// neighborhood, which no key declares a bound for.
pub fn observation_work_bound(key: &WorthQueryApplicationFactKey) -> Option<u64> {
    match key {
        WorthQueryApplicationFactKey::SourcePublication(_)
        | WorthQueryApplicationFactKey::ManagedIndexSource(_)
        | WorthQueryApplicationFactKey::AppliedSource(_)
        | WorthQueryApplicationFactKey::SourceReadAuthorization(_)
        | WorthQueryApplicationFactKey::StructuralWalk(_)
        | WorthQueryApplicationFactKey::ComponentSelection(_)
        | WorthQueryApplicationFactKey::Aggregate(_) => None,
        WorthQueryApplicationFactKey::Entity { .. }
        | WorthQueryApplicationFactKey::Field { .. }
        | WorthQueryApplicationFactKey::AspectPresence { .. } => Some(1),
        WorthQueryApplicationFactKey::RelationField(_)
        | WorthQueryApplicationFactKey::Relation { .. }
        | WorthQueryApplicationFactKey::PersistentGroup(_)
        | WorthQueryApplicationFactKey::PersistentNameHistory(_) => None,
        WorthQueryApplicationFactKey::Adjacency {
            maximum_work_units, ..
        } => u64::try_from(*maximum_work_units).ok()?.checked_add(1),
    }
}

/// The fact `key` names as `snapshot` holds it, or the denial seal gives when
/// it cannot be observed there.
pub fn observe_fact(
    execution: &worth_execution::ExecutionRequest<'_, '_>,
    runtime: &RelationalRuntime,
    snapshot: &SnapshotHandle,
    layout: &WorthQueryPrimaryGraphLayout,
    key: &WorthQueryApplicationFactKey,
) -> Result<WorthQueryApplicationObservedFact, WorthQueryApplicationAttemptDenial> {
    observe_fact_inner(
        execution,
        Basis::Committed { runtime, snapshot },
        layout,
        key,
        false,
    )
}

/// Retained comparisons have already been bounded by the computation's
/// declaration. They do not add work a fresh call would not perform.
pub fn observe_admitted_fact(
    execution: &worth_execution::ExecutionRequest<'_, '_>,
    runtime: &RelationalRuntime,
    snapshot: &SnapshotHandle,
    layout: &WorthQueryPrimaryGraphLayout,
    key: &WorthQueryApplicationFactKey,
) -> Result<WorthQueryApplicationObservedFact, WorthQueryApplicationAttemptDenial> {
    super::super::super::fact_verification_observation::retained_native();
    observe_fact_inner(
        execution,
        Basis::Committed { runtime, snapshot },
        layout,
        key,
        true,
    )
}

pub fn observe_applied_fact(
    execution: &worth_execution::ExecutionRequest<'_, '_>,
    layout: &WorthQueryPrimaryGraphLayout,
    key: &WorthQueryApplicationFactKey,
    pin: &worth_relational::facade::runtime::RelationalPinnedRead<
        worth_relational::facade::runtime::RelationalAppliedCandidateReadIdentity,
    >,
) -> Result<WorthQueryApplicationObservedFact, WorthQueryApplicationAttemptDenial> {
    observe_fact_inner(execution, Basis::Applied(pin), layout, key, false)
        .and_then(|fact| relation_coherence::require(execution, pin, fact))
}

/// As with the committed comparator, the owning computation has already
/// admitted the complete retained observation bound. Data comes from D only.
pub fn observe_admitted_applied_fact(
    execution: &worth_execution::ExecutionRequest<'_, '_>,
    layout: &WorthQueryPrimaryGraphLayout,
    key: &WorthQueryApplicationFactKey,
    pin: &worth_relational::facade::runtime::RelationalPinnedRead<
        worth_relational::facade::runtime::RelationalAppliedCandidateReadIdentity,
    >,
) -> Result<WorthQueryApplicationObservedFact, WorthQueryApplicationAttemptDenial> {
    super::super::super::fact_verification_observation::retained_native();
    observe_fact_inner(execution, Basis::Applied(pin), layout, key, true)
        .and_then(|fact| relation_coherence::require(execution, pin, fact))
}

fn observe_fact_inner(
    execution: &worth_execution::ExecutionRequest<'_, '_>,
    basis: Basis<'_>,
    layout: &WorthQueryPrimaryGraphLayout,
    key: &WorthQueryApplicationFactKey,
    admitted: bool,
) -> Result<WorthQueryApplicationObservedFact, WorthQueryApplicationAttemptDenial> {
    match key {
        WorthQueryApplicationFactKey::SourcePublication(_)
        | WorthQueryApplicationFactKey::ManagedIndexSource(_)
        | WorthQueryApplicationFactKey::AppliedSource(_)
        | WorthQueryApplicationFactKey::SourceReadAuthorization(_)
        | WorthQueryApplicationFactKey::StructuralWalk(_)
        | WorthQueryApplicationFactKey::ComponentSelection(_)
        | WorthQueryApplicationFactKey::Aggregate(_) => Err(denial(
            WorthQueryApplicationAttemptDenialKind::UndeclaredDecisionRead,
            "fresh source-query read required",
        )),
        WorthQueryApplicationFactKey::PersistentGroup(read) => basis.observe_group(read),
        WorthQueryApplicationFactKey::PersistentNameHistory(read) => {
            basis.observe_name_history(read)
        }
        WorthQueryApplicationFactKey::Entity { entity, entity_id } => {
            let kind = layout.entity_kind(entity).ok_or_else(|| {
                denial(
                    WorthQueryApplicationAttemptDenialKind::UndeclaredDecisionRead,
                    entity,
                )
            })?;
            let exists = basis
                .projection()
                .map(|view| {
                    let project =
                        |record: worth_relational::facade::runtime::EntityProjectionRecord<'_>| {
                            Some(
                                record.kind_id() == kind
                                    && record.lifecycle() == RecordLifecycleState::Live,
                            )
                        };
                    let observation = if admitted {
                        view.entity_record_with_projection_scope_admitted(
                            execution,
                            *entity_id,
                            ProjectionAspectScope::empty(),
                            |_| Ok::<_, std::convert::Infallible>(()),
                            project,
                        )
                        .map(|result| result.unwrap_or_else(|never| match never {}))
                    } else {
                        view.entity_record_with_projection_scope(
                            execution,
                            *entity_id,
                            ProjectionAspectScope::empty(),
                            project,
                        )
                    };
                    observation.map_err(|cause| {
                        WorthQueryApplicationAttemptDenial::relational_read_stopped(cause, entity)
                    })
                })
                .transpose()?
                .flatten()
                .unwrap_or(false);
            if !exists {
                return Err(denial(
                    WorthQueryApplicationAttemptDenialKind::MissingAuthoritativeFact,
                    entity,
                ));
            }
            Ok(WorthQueryApplicationObservedFact::Entity {
                entity_id: *entity_id,
                kind,
            })
        }
        WorthQueryApplicationFactKey::AspectPresence {
            entity,
            entity_id,
            locator,
        } => {
            let aspect = locator.aspect().aspect_key();
            let kind = layout.entity_kind(entity).ok_or_else(|| {
                denial(
                    WorthQueryApplicationAttemptDenialKind::UndeclaredDecisionRead,
                    entity,
                )
            })?;
            let present = match basis {
                Basis::Applied(pin) => super::super::observation::observe_aspect_presence_in_view(
                    &pin.project_candidate(),
                    execution,
                    *entity_id,
                    kind,
                    aspect,
                ),
                Basis::Committed { runtime, snapshot } => {
                    super::super::observation::observe_aspect_presence(
                        runtime, execution, snapshot, *entity_id, kind, aspect,
                    )
                }
            }
            .map_err(|cause| {
                WorthQueryApplicationAttemptDenial::relational_read_stopped(cause, entity)
            })?
            .ok_or_else(|| {
                denial(
                    WorthQueryApplicationAttemptDenialKind::MissingAuthoritativeFact,
                    entity,
                )
            })?;
            Ok(WorthQueryApplicationObservedFact::AspectPresence {
                entity_id: *entity_id,
                kind,
                aspect: aspect.clone(),
                present,
            })
        }
        WorthQueryApplicationFactKey::Field {
            entity,
            entity_id,
            locator,
        } => {
            let kind = layout.entity_kind(entity).ok_or_else(|| {
                denial(
                    WorthQueryApplicationAttemptDenialKind::UndeclaredDecisionRead,
                    entity,
                )
            })?;
            let observation = match basis {
                Basis::Applied(pin) => super::super::observation::observe_field_from_view_admitted(
                    &pin.project_candidate(),
                    execution,
                    *entity_id,
                    kind,
                    locator,
                    |raw| {
                        super::super::observation::WorthQueryApplicationFieldObservation::from(raw)
                    },
                ),
                Basis::Committed { runtime, snapshot } if admitted => {
                    super::super::observation::observe_field_observation_borrowed_admitted(
                        runtime,
                        execution,
                        snapshot,
                        *entity_id,
                        kind,
                        locator,
                        |raw| {
                            super::super::observation::WorthQueryApplicationFieldObservation::from(
                                raw,
                            )
                        },
                    )
                }
                Basis::Committed { runtime, snapshot } => super::super::observation::observe_field(
                    runtime, execution, snapshot, *entity_id, kind, locator,
                ),
            }?
            .ok_or_else(|| {
                denial(
                    WorthQueryApplicationAttemptDenialKind::MissingAuthoritativeFact,
                    entity,
                )
            })?;
            let fact = match observation {
                super::super::observation::WorthQueryApplicationFieldObservation::Present(
                    value,
                ) => WorthQueryApplicationObservedFact::Field {
                    entity_id: *entity_id,
                    kind,
                    locator: locator.clone(),
                    value,
                },
                super::super::observation::WorthQueryApplicationFieldObservation::Absent
                    if layout.field_is_optional(entity, locator) =>
                {
                    WorthQueryApplicationObservedFact::AbsentField {
                        entity_id: *entity_id,
                        kind,
                        locator: locator.clone(),
                    }
                }
                super::super::observation::WorthQueryApplicationFieldObservation::AspectAbsent
                    if layout.aspect_is_optional(entity, locator) => {
                        WorthQueryApplicationObservedFact::OptionalAspectAbsent {
                            entity_id: *entity_id, kind, locator: locator.clone(),
                        }
                    }
                super::super::observation::WorthQueryApplicationFieldObservation::AspectAbsent
                | super::super::observation::WorthQueryApplicationFieldObservation::UnsupportedAspectShape
                | super::super::observation::WorthQueryApplicationFieldObservation::Absent => {
                    return Err(denial(
                        WorthQueryApplicationAttemptDenialKind::MissingAuthoritativeFact,
                        entity,
                    ));
                }
            };
            Ok(fact)
        }
        WorthQueryApplicationFactKey::RelationField(read) => {
            use super::super::fact::relation_field::RelationFieldRevision;
            let kind = layout.relation(&read.relation).ok_or_else(|| denial(
                WorthQueryApplicationAttemptDenialKind::UndeclaredDecisionRead, &read.relation,
            ))?.kind;
            let absent = || denial(WorthQueryApplicationAttemptDenialKind::MissingAuthoritativeFact, &read.relation);
            let view = basis.projection().ok_or_else(absent)?;
            let observed = RelationFieldRevision::observe(execution, &view, kind, read.edge, &read.locator)
                .map_err(|cause| WorthQueryApplicationAttemptDenial::relational_read_stopped(cause, &read.relation))?
                .ok_or_else(absent)?;
            Ok(WorthQueryApplicationObservedFact::RelationFieldRevision(observed))
        }
        WorthQueryApplicationFactKey::Relation { relation, from, to } => {
            let layout = layout.relation(relation).ok_or_else(|| {
                denial(
                    WorthQueryApplicationAttemptDenialKind::UndeclaredDecisionRead,
                    relation,
                )
            })?;
            let matching_relations = match basis {
                Basis::Applied(pin) => super::super::fact::observe_adjacency_in_pin(
                    pin,
                    execution,
                    layout.kind,
                    *from,
                    super::super::fact::WorthQueryApplicationAdjacencyDirection::Outgoing,
                    None,
                )?
                .ok_or_else(|| {
                    denial(
                        WorthQueryApplicationAttemptDenialKind::MissingAuthoritativeFact,
                        relation,
                    )
                })?
                .into_iter()
                .filter(|record| record.to == *to)
                .map(|record| record.relation_id)
                .collect(),
                Basis::Committed { runtime, snapshot } => {
                    super::super::observation::exact_relations(
                        runtime,
                        execution,
                        snapshot,
                        layout.kind,
                        *from,
                        *to,
                    )?
                }
            };
            Ok(WorthQueryApplicationObservedFact::Relation {
                relation_kind: layout.kind,
                from: *from,
                to: *to,
                matching_relations,
            })
        }
        WorthQueryApplicationFactKey::Adjacency {
            relation,
            anchor,
            direction,
            maximum_work_units,
        } => {
            let layout = layout.relation(relation).ok_or_else(|| {
                denial(
                    WorthQueryApplicationAttemptDenialKind::UndeclaredDecisionRead,
                    relation,
                )
            })?;
            let relations = match basis {
                Basis::Applied(pin) => super::super::fact::observe_adjacency_in_pin(
                    pin,
                    execution,
                    layout.kind,
                    *anchor,
                    *direction,
                    Some(*maximum_work_units),
                ),
                Basis::Committed { runtime, snapshot } => observe_adjacency(
                    runtime,
                    execution,
                    snapshot,
                    layout.kind,
                    *anchor,
                    *direction,
                    *maximum_work_units,
                ),
            }?;
            let relations = relations.ok_or_else(|| {
                denial(
                    WorthQueryApplicationAttemptDenialKind::DecisionFactBudgetExceeded,
                    relation,
                )
            })?;
            Ok(WorthQueryApplicationObservedFact::Adjacency {
                relation_kind: layout.kind,
                anchor: *anchor,
                direction: *direction,
                maximum_work_units: *maximum_work_units,
                relations,
            })
        }
    }
}
