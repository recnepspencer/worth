use super::super::super::observation::WorthQueryApplicationFieldObservation as FieldObservation;
use super::super::{
    effect_support::CoupledImages, image::FactReadImage,
    WorthQueryApplicationAdjacencyDirection as Direction,
};
use super::{
    attempt_failure, Comparison, Stop, WorthQueryApplicationObservedFact,
    WorthQuerySourceCurrentnessFailure as Failure,
};
use crate::domain_computation::primary_graph::source_read_verification::SourceReadVerification;
use worth_execution::ExecutionRequest;
use worth_query_execution_runtime::facade::WorthQueryApplicationAttemptDenial as Denial;
use worth_relational::facade::identity::{EntityId, KindId};
use worth_relational::facade::runtime::{
    RelationalAppliedCandidateReadIdentity, RelationalPinnedRead,
};

fn observed(result: Result<bool, Failure>) -> Result<bool, Stop> {
    result.map_err(Stop::Observation)
}

type Candidate = RelationalPinnedRead<RelationalAppliedCandidateReadIdentity>;

impl WorthQueryApplicationObservedFact {
    pub(in super::super) fn compare_observation(
        &self,
        image: &FactReadImage<'_>,
        execution: &ExecutionRequest<'_, '_>,
        comparison: Comparison<'_>,
    ) -> Result<bool, Stop> {
        // The selected coordinate is shared by recorded and paired reads. The
        // paired read keeps both real roots and any typed native denial.
        macro_rules! support {
            ($pair:ident => $read:expr) => {
                if let Comparison::Coupled($pair) = comparison {
                    return ($read).map_err(Stop::Support);
                }
            };
        }
        let source_currentness = matches!(comparison, Comparison::SourceCurrentness);
        let FactReadImage {
            runtime,
            before: snapshot,
            applied,
        } = *image;
        let verification =
            |pin: &Candidate| SourceReadVerification::open_applied(runtime, snapshot, pin);
        match self {
            Self::RelationFieldRevision(observed_field) => {
                support!(pair => pair.recorded_equal(self, execution));
                let unavailable = Stop::Observation(Failure::Unavailable);
                let view = image.view().ok_or(unavailable)?;
                let equal = observed_field.remains_equal(execution, &view);
                observed(equal.map_err(Failure::Execution))
            }
            Self::SourceReadAuthorization { observation } => {
                support!(pair =>
                    { if observation.applied_candidate().is_some() { observation.supports_final_candidate(execution, runtime, snapshot, pair.complete) } else { pair.recorded_equal(self, execution) } }
                );
                observed(compare_authorization(observation, image, execution))
            }
            Self::ManagedIndexSource { observation } => {
                support!(pair => paired_managed_index(self, observation, execution, runtime, snapshot, pair));
                observed(compare_managed_index(observation, image, execution))
            }
            Self::ComponentSelection { observation } => {
                support!(pair =>
                    observation.support_equal_between(execution, runtime, snapshot, pair.after_own, pair.complete)
                );
                observed(match applied {
                    Some(pin) => verification(pin).check_component(observation, execution, None),
                    None => observation.remains_equal(runtime, execution, snapshot, None),
                })
            }
            Self::Aggregate { observation } => {
                support!(pair =>
                    observation.support_equal_between(execution, pair.after_own, pair.complete).map_err(source_stop)
                );
                observed(match applied {
                    Some(pin) => verification(pin).check_aggregate(observation, execution, None),
                    None => observation.remains_equal(runtime, execution, snapshot, None),
                })
            }
            Self::DerivedSource { observation } => {
                support!(pair =>
                    observation.support_equal_between(execution, pair.after_own, pair.complete).map_err(source_stop)
                );
                observed(match applied {
                    Some(pin) => verification(pin).check_derived(observation, execution, None),
                    None => observation.remains_equal(runtime, execution, snapshot),
                })
            }
            Self::StructuralWalk { observation } => {
                support!(pair =>
                    observation.support_equal_between(execution, pair.after_own, pair.complete).map_err(source_stop)
                );
                observed(match applied {
                    Some(pin) => verification(pin).check_walk(observation, execution, None),
                    None => observation.remains_equal(runtime, execution, snapshot),
                })
            }
            Self::IndexedRelationSelection { observation } => {
                support!(pair =>
                    observation.support_equal(pair.after_own, pair.complete, execution).map_err(source_stop)
                );
                observed(match applied {
                    Some(pin) => observation.equal_on_pin(pin, execution),
                    None => observation.remains_equal(runtime, execution, snapshot),
                })
            }
            Self::OwnedChild { observation } => {
                support!(pair =>
                    observation.support_equal(pair.after_own, pair.complete, execution).map_err(source_stop)
                );
                observed(match applied {
                    Some(pin) => observation.equal_on_pin(pin, execution),
                    None => observation.remains_equal(runtime, execution, snapshot),
                })
            }
            Self::SourcePublication { observation } => {
                support!(pair => paired_publication(observation, execution, runtime, snapshot, pair));
                observed(compare_publication(observation, image, execution))
            }
            Self::PersistentGroup { read, answer } => {
                let pair = match comparison {
                    Comparison::Coupled(pair) => Some(pair),
                    _ => None,
                };
                compare_group(read, answer, image, execution, pair)
            }
            Self::PersistentNameHistory { .. } if applied.is_some() => observed(Ok(false)),
            Self::PersistentNameHistory { read, answer } => observed(
                read.remains_equal(answer, runtime, snapshot)
                    .map_err(|_| Failure::Unavailable),
            ),
            Self::RetiredOutputEntity {
                entity_id,
                kind,
                created_at,
                deleted_at,
                ..
            } => {
                support!(pair => pair.entity(execution, *entity_id));
                observed(Ok(super::super::retirement_equality::remains_equal(
                    image.view().as_ref(),
                    execution,
                    *entity_id,
                    *kind,
                    *created_at,
                    *deleted_at,
                )
                .map_err(Failure::Execution)?))
            }
            Self::SourceEntity { entity_id } => {
                support!(pair => pair.entity(execution, *entity_id));
                observed(source_entity_equal(image, execution, *entity_id))
            }
            Self::AspectPresence {
                entity_id,
                kind,
                aspect,
                present,
            } => {
                support!(pair => pair.aspect(execution, *entity_id, aspect));
                observed(Ok(image
                    .aspect_presence(execution, *entity_id, *kind, aspect)
                    .map_err(Failure::Execution)?
                    == Some(*present)))
            }
            Self::SourceAspectRevision {
                entity_id,
                aspect,
                native_revision,
            } => {
                support!(pair => pair.aspect(execution, *entity_id, aspect));
                observed(aspect_revision_equal(
                    image,
                    execution,
                    *entity_id,
                    aspect,
                    *native_revision,
                    source_currentness,
                ))
            }
            Self::SourceFieldRevision {
                entity_id,
                locator,
                native_revision,
            } => {
                support!(pair => pair.field(execution, *entity_id, locator));
                observed(field_revision_equal(
                    image,
                    execution,
                    *entity_id,
                    locator,
                    *native_revision,
                    source_currentness,
                ))
            }
            Self::SourceAdjacencyRevision {
                relation_kind,
                anchor,
                direction,
                native_revision,
                comparison_work_limit,
                ..
            } => {
                if *comparison_work_limit == 0 {
                    return Err(Stop::Observation(Failure::WorkBudgetExceeded));
                }
                support!(pair => pair.source_adjacency(execution, *relation_kind, *anchor, *direction));
                observed(adjacency_revision_equal(
                    image,
                    execution,
                    *anchor,
                    *relation_kind,
                    *direction,
                    *native_revision,
                ))
            }
            Self::Entity { entity_id, kind } => {
                support!(pair => pair.entity(execution, *entity_id));
                observed(Ok(image
                    .live_kind(execution, *entity_id)
                    .map_err(Failure::Execution)?
                    .ok_or(Failure::Unavailable)?
                    == Some(*kind)))
            }
            Self::Relation {
                relation_kind,
                from,
                to,
                matching_relations,
            } => {
                support!(pair => pair.relation(execution, *relation_kind, *from, *to));
                observed(relation_equal(
                    image,
                    execution,
                    *relation_kind,
                    *from,
                    *to,
                    matching_relations,
                    source_currentness,
                ))
            }
            Self::Adjacency {
                relation_kind,
                anchor,
                direction,
                maximum_work_units,
                relations,
            } => {
                support!(pair =>
                    pair.adjacency(execution, *relation_kind, *anchor, *direction, *maximum_work_units, false)
                );
                observed(Ok(observe_adjacency(
                    image,
                    execution,
                    *relation_kind,
                    *anchor,
                    *direction,
                    *maximum_work_units,
                )? == *relations))
            }
            Self::IndexedEntitySelection { .. } => {
                compare_indexed_selection(self, image, execution, comparison)
            }
            Self::WorkflowDefinitionPredecessor {
                relation_kind,
                lineage,
                expected_definition,
                maximum_work_units,
            } => {
                support!(pair =>
                    paired_workflow_definition(pair, execution, *relation_kind, *lineage, *maximum_work_units)
                );
                observed(workflow_definition_equal(
                    image,
                    execution,
                    *relation_kind,
                    *lineage,
                    *expected_definition,
                    *maximum_work_units,
                ))
            }
            Self::WorkflowDefinitionCurrent {
                relation_kind,
                lineage,
                expected_definition,
                maximum_work_units,
            } => {
                support!(pair =>
                    paired_workflow_definition(pair, execution, *relation_kind, Some(*lineage), *maximum_work_units)
                );
                observed(workflow_definition_equal(
                    image,
                    execution,
                    *relation_kind,
                    Some(*lineage),
                    Some(*expected_definition),
                    *maximum_work_units,
                ))
            }
            Self::WorkflowInstanceCapacity {
                relation_kind,
                lineage,
                maximum_instances,
                instances,
            } => {
                support!(pair =>
                    pair.adjacency(execution, *relation_kind, *lineage, Direction::Incoming, workflow_capacity_work_limit(*maximum_instances)?, true)
                );
                observed(workflow_capacity_equal(
                    image,
                    execution,
                    *relation_kind,
                    *lineage,
                    *maximum_instances,
                    instances,
                ))
            }
            // This is an immutable published journal prefix, independent of
            // staged workflow links.
            Self::WorkflowHistoryBasis {
                requirement,
                transition_count,
                snapshot: origin,
                ..
            } => observed(Ok(super::super::workflow_history_basis::remains_equal(
                runtime,
                snapshot,
                origin,
                *requirement,
                *transition_count,
            ))),
            Self::Field { .. } | Self::AbsentField { .. } | Self::OptionalAspectAbsent { .. }
                if source_currentness && applied.is_none() =>
            {
                observed(Err(Failure::Unavailable))
            }
            Self::Field {
                entity_id,
                kind,
                locator,
                value,
            } => {
                support!(pair => pair.field(execution, *entity_id, locator));
                observed(Ok(matches!(
                    image.field(execution, *entity_id, *kind, locator).map_err(Failure::Execution)?,
                    Some(FieldObservation::Present(current)) if current == *value,
                )))
            }
            Self::AbsentField {
                entity_id,
                kind,
                locator,
            } => {
                support!(pair => pair.field(execution, *entity_id, locator));
                observed(Ok(matches!(
                    image
                        .field(execution, *entity_id, *kind, locator)
                        .map_err(Failure::Execution)?,
                    Some(FieldObservation::Absent),
                )))
            }
            Self::OptionalAspectAbsent {
                entity_id,
                kind,
                locator,
            } => {
                support!(pair => pair.aspect(execution, *entity_id, locator.aspect().aspect_key()));
                observed(Ok(matches!(
                    image
                        .field(execution, *entity_id, *kind, locator)
                        .map_err(Failure::Execution)?,
                    Some(FieldObservation::AspectAbsent),
                )))
            }
        }
    }
}

pub(in super::super) mod workflow;
use workflow::{observe_adjacency, workflow_capacity_equal, workflow_definition_equal};

mod controls;
mod indexed;
use indexed::compare_indexed_selection;
mod physical;
use super::super::effect_support::source_stop;
use controls::{
    compare_authorization, compare_group, compare_managed_index, compare_publication,
    paired_managed_index, paired_publication,
};
use physical::{
    adjacency_revision_equal, aspect_revision_equal, field_revision_equal, relation_equal,
    source_entity_equal,
};
use workflow::{paired_workflow_definition, workflow_capacity_work_limit};
