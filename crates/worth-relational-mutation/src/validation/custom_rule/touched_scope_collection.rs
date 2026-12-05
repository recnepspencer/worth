use crate::authority::commit::semantic_plan::meaning::RelationalSemanticPlan;
use crate::contracts::validation::data::custom_rule::touched_scope::planned_records::{
    PlannedEntityCreate, PlannedRelationCreate, PlannedRelationEndpointUpdate,
    PlannedRelationEndpointUpdateOwnerPort as _,
};
use crate::contracts::validation::data::descriptor::CustomInvariantAccessContractOwnerPort as _;
use std::collections::BTreeSet;

use crate::contracts::transactions::data::intents::mutation_intent::{
    CreateIntent, EntityMutationIntent, MutationIntent, RelationMutationIntent,
};
use crate::contracts::transactions::data::primitives::RecordRef;
use crate::contracts::validation::data::custom_rule::touched_scope::TouchedStructuralSet;
use crate::validation::engine::state_view::InvariantStateView;

use super::affected_record_filter::AffectedRecords;

pub mod claim_nested;
mod relation_endpoints;
use claim_nested::claim_intent_nested_allocations;

pub(crate) fn collect_touched_structural_set(
    state_view: &InvariantStateView<'_>,
    before_image_view: Option<&InvariantStateView<'_>>,
    semantic_plan: Option<RelationalSemanticPlan<'_>>,
    access: &crate::contracts::validation::data::descriptor::CustomInvariantAccessContract,
    work: &super::CustomInvariantWorkMeter,
) -> TouchedStructuralSet {
    let mut affected = AffectedRecords::new(state_view, before_image_view, access);
    let mut touched_partitions = BTreeSet::new();
    let mut planned_entity_deletes = Vec::new();
    let mut planned_entity_creates = Vec::new();
    let mut planned_relation_creates = Vec::new();
    let mut planned_relation_deletes = Vec::new();
    let mut planned_relation_endpoint_updates = Vec::new();

    if let Some(ids) =
        state_view.touched_visible_entity_ids_with_budget(|units| work.try_charge(units))
    {
        for entity_id in ids.iter().copied() {
            affected.entity(entity_id);
        }
    }
    if let Some(ids) =
        state_view.touched_visible_relation_ids_with_budget(|units| work.try_charge(units))
    {
        for relation_id in ids.iter().copied() {
            affected.relation(relation_id);
        }
    }

    if let Some(plan) = semantic_plan {
        if let Some(selection) = plan.selection()
            && work.try_charge(1)
        {
            touched_partitions.insert(selection.entity().partition_id);
            affected.entity(selection.entity());
        }
        for intent in &plan.commands().merged_intents {
            if !work.try_charge(1) || !claim_intent_nested_allocations(intent, access, work) {
                break;
            }
            intent.seed_touched_partitions(&mut touched_partitions);
            match intent {
                MutationIntent::Create(CreateIntent::Entity(spec)) => {
                    if access.affects_entity(spec.kind_id) {
                        planned_entity_creates.push(PlannedEntityCreate::new(
                            spec.partition_id,
                            spec.kind_id,
                            spec.client_key.clone(),
                        ));
                    }
                }
                MutationIntent::Create(CreateIntent::EntityAspects(spec)) => {
                    if access.affects_entity(spec.kind_id) {
                        planned_entity_creates.push(PlannedEntityCreate::new(
                            spec.partition_id,
                            spec.kind_id,
                            spec.client_key.clone(),
                        ));
                    }
                }
                MutationIntent::Create(CreateIntent::BulkEntities(spec)) => {
                    if access.affects_entity(spec.kind_id) {
                        if !work.try_charge(spec.client_keys.len()) {
                            break;
                        }
                        for client_key in spec.client_keys.iter() {
                            if !work.try_charge(0) {
                                break;
                            }
                            planned_entity_creates.push(PlannedEntityCreate::new(
                                spec.partition_id,
                                spec.kind_id,
                                client_key.clone(),
                            ));
                        }
                    }
                }
                MutationIntent::Create(CreateIntent::Relation(spec)) => {
                    affected.endpoints(&spec.source, &spec.target);
                    if access.affects_relation(spec.kind_id) {
                        planned_relation_creates.push(PlannedRelationCreate::new(
                            spec.partition_id,
                            spec.kind_id,
                            spec.client_key.clone(),
                            spec.source.clone(),
                            spec.target.clone(),
                        ));
                    }
                }
                MutationIntent::Create(CreateIntent::RelationAspects(spec)) => {
                    affected.endpoints(&spec.source, &spec.target);
                    if access.affects_relation(spec.kind_id) {
                        planned_relation_creates.push(PlannedRelationCreate::new(
                            spec.partition_id,
                            spec.kind_id,
                            spec.client_key.clone(),
                            spec.source.clone(),
                            spec.target.clone(),
                        ));
                    }
                }
                MutationIntent::Create(CreateIntent::BulkRelations(spec)) => {
                    if !work.try_charge(spec.endpoints.len().saturating_mul(2)) {
                        break;
                    }
                    for (source, target) in &spec.endpoints {
                        if !work.try_charge(0) {
                            break;
                        }
                        affected.endpoints(source, target);
                    }
                    if access.affects_relation(spec.kind_id) {
                        if !work.try_charge(spec.client_keys.len()) {
                            break;
                        }
                        for ((source, target), client_key) in
                            spec.endpoints.iter().zip(spec.client_keys.iter())
                        {
                            if !work.try_charge(0) {
                                break;
                            }
                            planned_relation_creates.push(PlannedRelationCreate::new(
                                spec.partition_id,
                                spec.kind_id,
                                client_key.clone(),
                                source.clone(),
                                target.clone(),
                            ));
                        }
                    }
                }
                MutationIntent::Entity(intent) => {
                    let id = match intent {
                        EntityMutationIntent::UpdateFields(spec) => spec.entity_id,
                        EntityMutationIntent::ApplyAspectPatch(spec) => spec.entity_id,
                        EntityMutationIntent::Revalidate(spec) => spec.entity_id,
                        EntityMutationIntent::Replace(spec) => spec.entity_id,
                        EntityMutationIntent::Delete(spec) => spec.entity_id,
                    };
                    if affected.entity(id) && matches!(intent, EntityMutationIntent::Delete(_)) {
                        planned_entity_deletes.push(id);
                    }
                }
                MutationIntent::Relation(RelationMutationIntent::UpdateEndpoints(spec)) => {
                    affected.relation(spec.relation_id);
                    affected.endpoints(&spec.source, &spec.target);
                    if access.affects_relation(spec.kind_id) {
                        planned_relation_endpoint_updates.push(PlannedRelationEndpointUpdate::new(
                            spec.relation_id,
                            spec.kind_id,
                            spec.source.clone(),
                            spec.target.clone(),
                        ));
                    }
                }
                MutationIntent::Relation(RelationMutationIntent::ApplyAspectPatch(spec)) => {
                    affected.relation(spec.relation_id);
                }
                MutationIntent::Relation(RelationMutationIntent::Revalidate(spec)) => {
                    affected.relation(spec.relation_id);
                }
                MutationIntent::Relation(RelationMutationIntent::Delete(spec)) => {
                    if affected.relation(spec.relation_id) {
                        planned_relation_deletes.push(spec.relation_id);
                    }
                }
                MutationIntent::Materialization(intent) => match intent.record() {
                    RecordRef::Entity(entity_id) => {
                        affected.entity(entity_id);
                    }
                    RecordRef::Relation(relation_id) => {
                        affected.relation(relation_id);
                    }
                },
            }
        }
    }

    relation_endpoints::include_touched_endpoints(
        &mut affected.entities,
        &affected.relations,
        &mut touched_partitions,
        state_view,
        before_image_view,
        work,
    );

    TouchedStructuralSet::new(
        affected.entities.into_iter().collect::<Vec<_>>().into(),
        affected.relations.into_iter().collect::<Vec<_>>().into(),
        touched_partitions.into_iter().collect::<Vec<_>>().into(),
        planned_entity_deletes.into(),
        planned_entity_creates.into(),
        planned_relation_creates.into(),
        planned_relation_deletes.into(),
        planned_relation_endpoint_updates.into(),
    )
}
