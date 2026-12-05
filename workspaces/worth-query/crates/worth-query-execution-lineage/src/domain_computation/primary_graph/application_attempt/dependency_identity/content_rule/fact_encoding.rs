use super::{leaf, Fact};
use crate::domain_computation::primary_graph::application_attempt::{
    fact::{
        owned_child::{OwnedChildObservation, OwnedChildPoint},
        persistent_group::{PersistentGroupAnswer, PersistentGroupRead, PersistentGroupSubject},
        persistent_name_history::{
            PersistentNameHistoryAnswer, PersistentNameHistoryQuestion, PersistentNameHistoryRead,
        },
        relation_field::RelationFieldRevision,
    },
    WorthQueryApplicationAdjacencyDirection, WorthQueryApplicationObservedRelation,
    WorthQueryApplicationSourceAdjacencyEndpoints,
};
use crate::domain_computation::primary_graph::output_lineage::current_selection::{
    FamilySelectionAddress, ObservedCurrentOutput, SelectionAnswer,
};
use worth_foundational::facade::{AspectKey, AspectValue, FieldKey};
use worth_foundational_identities::facade::CanonicalDigestId;
use worth_query_execution_contracts::facade::WorthQueryOperationScopeEntityBinding;
use worth_query_installation::facade::ApplicationSchemaBindingIdentity;
use worth_relational::facade::{
    identity::{EntityId, KindId, PartitionId, RelationId, VersionId},
    indexes::{
        DerivedIndexDefinition, DerivedIndexId, DerivedIndexKind, RetainedDerivedIndexDefinition,
    },
    lineage::PersistentNameSubjectKind,
    runtime::{RelationalAdjacencyDirection, RelationalFieldPresence, RelationalFieldRevision},
    transactions::planned_single_field_locator,
};

#[test]
fn relation_field_revisions_form_canonical_leaves() {
    let edge = WorthQueryApplicationObservedRelation {
        relation_id: RelationId::new(PartitionId::main(), 7, 1),
        from: EntityId::new(PartitionId::main(), 4, 1),
        to: EntityId::new(PartitionId::main(), 5, 1),
    };
    let locator = planned_single_field_locator(
        AspectKey::new("edge-payload").unwrap(),
        FieldKey::new("weight").unwrap(),
    );
    for revision in [
        Some(RelationalFieldRevision::new(
            VersionId(12),
            RelationalFieldPresence::Present,
        )),
        Some(RelationalFieldRevision::new(
            VersionId(13),
            RelationalFieldPresence::Absent,
        )),
        None,
    ] {
        assert_canonical_leaf(Fact::RelationFieldRevision(RelationFieldRevision {
            kind: KindId::new(3),
            edge,
            locator: locator.clone(),
            revision,
        }));
    }
}

#[test]
fn record_observations_form_canonical_leaves() {
    let partition = PartitionId::main();
    let entity_id = EntityId::new(partition, 4, 1);
    let neighbor = EntityId::new(partition, 5, 1);
    let relation_id = RelationId::new(partition, 7, 1);
    let kind = KindId::new(2);
    let relation_kind = KindId::new(3);
    let aspect = AspectKey::new("details").unwrap();
    let locator = planned_single_field_locator(aspect.clone(), FieldKey::new("weight").unwrap());
    for fact in [
        Fact::RetiredOutputEntity {
            entity_id,
            kind,
            created_at: VersionId(1),
            deleted_at: VersionId(12),
            read_locator: "application-entity:0:4:1:kind:2".to_owned(),
        },
        Fact::SourceEntity { entity_id },
        Fact::SourceAspectRevision {
            entity_id,
            aspect: aspect.clone(),
            native_revision: Some(12),
        },
        Fact::SourceFieldRevision {
            entity_id,
            locator: locator.clone(),
            native_revision: Some(RelationalFieldRevision::new(
                VersionId(12),
                RelationalFieldPresence::Present,
            )),
        },
        Fact::SourceAdjacencyRevision {
            relation_kind,
            anchor: entity_id,
            direction: RelationalAdjacencyDirection::Outgoing,
            native_revision: Some(VersionId(12)),
            comparison_work_limit: 32,
            endpoints: WorthQueryApplicationSourceAdjacencyEndpoints::from_observed(
                &[neighbor],
                worth_execution::ExecutionAllocationPolicy::SystemAllocation,
                None,
            )
            .unwrap(),
        },
        Fact::Entity { entity_id, kind },
        Fact::Field {
            entity_id,
            kind,
            locator: locator.clone(),
            value: AspectValue::UInt64(8),
        },
        Fact::AbsentField {
            entity_id,
            kind,
            locator: locator.clone(),
        },
        Fact::OptionalAspectAbsent {
            entity_id,
            kind,
            locator,
        },
        Fact::AspectPresence {
            entity_id,
            kind,
            aspect,
            present: true,
        },
        Fact::Relation {
            relation_kind,
            from: entity_id,
            to: neighbor,
            matching_relations: vec![relation_id],
        },
        Fact::Adjacency {
            relation_kind,
            anchor: entity_id,
            direction: WorthQueryApplicationAdjacencyDirection::Outgoing,
            maximum_work_units: 32,
            relations: vec![WorthQueryApplicationObservedRelation {
                relation_id,
                from: entity_id,
                to: neighbor,
            }],
        },
    ] {
        assert_canonical_leaf(fact);
    }
}

#[test]
fn keyed_selections_form_canonical_leaves() {
    let partition = PartitionId::main();
    let owner = EntityId::new(partition, 4, 1);
    let candidate = EntityId::new(partition, 5, 1);
    let entity_kind = KindId::new(2);
    let index_id = DerivedIndexId(13);
    let locator = planned_single_field_locator(
        AspectKey::new("details").unwrap(),
        FieldKey::new("name").unwrap(),
    );
    let value = AspectValue::String("shell".into());
    assert_canonical_leaf(Fact::IndexedEntitySelection {
        index_id,
        definition: RetainedDerivedIndexDefinition::from_owned(DerivedIndexDefinition {
            index_id,
            name: "shell.by-name".into(),
            kind: DerivedIndexKind::EntityField {
                field_locator: locator.clone(),
            },
            branch_scoped: true,
            unique_entity_kind: Some(entity_kind),
        }),
        entity_kind,
        locator: locator.clone(),
        value: value.clone(),
        candidate_limit: 4,
        candidates: vec![candidate],
    });
    assert_canonical_leaf(OwnedChildObservation::fact(
        OwnedChildPoint {
            owner,
            child_kind: entity_kind,
            relation_kind: KindId::new(3),
            index: DerivedIndexId(14),
            key_index: index_id,
            locator,
            key: value,
        },
        Some(candidate),
    ));
}

#[test]
fn persistent_name_observations_form_canonical_leaves() {
    assert_canonical_leaf(Fact::PersistentGroup {
        read: PersistentGroupRead {
            group_kind: "assembly".into(),
            member_kind: "part".into(),
            subject: PersistentGroupSubject::Resolution([1; 32]),
        },
        answer: PersistentGroupAnswer::Live(vec![([2; 32], vec![[3; 32]])]),
    });
    assert_canonical_leaf(Fact::PersistentNameHistory {
        read: PersistentNameHistoryRead {
            kind: "part".into(),
            subject: PersistentNameSubjectKind::Entity,
            question: PersistentNameHistoryQuestion::MemberGroups([3; 32]),
        },
        answer: PersistentNameHistoryAnswer::MemberGroups(vec![("assembly".into(), [2; 32])]),
    });
}

#[test]
fn current_output_selections_form_canonical_leaves() {
    let producer = EntityId::new(PartitionId::main(), 4, 1);
    let selected = EntityId::new(PartitionId::main(), 5, 1);
    let schema = ApplicationSchemaBindingIdentity::from_installed_parts(
        1,
        1,
        CanonicalDigestId::new([1; 32]),
        CanonicalDigestId::new([2; 32]),
    );
    assert_canonical_leaf(Fact::CurrentOutput {
        observation: std::sync::Arc::new(ObservedCurrentOutput {
            address: FamilySelectionAddress {
                runtime: 1,
                schema,
                scope: WorthQueryOperationScopeEntityBinding::from_entity(producer),
                family: "shell",
            },
            producer,
            producer_kind: KindId::new(2),
            answer: SelectionAnswer::Unique(selected),
            frontier: None,
        }),
    });
}

#[test]
fn workflow_definition_and_capacity_observations_form_canonical_leaves() {
    let partition = PartitionId::main();
    let lineage = EntityId::new(partition, 4, 1);
    let definition = EntityId::new(partition, 5, 1);
    let instance = EntityId::new(partition, 6, 1);
    let relation_kind = KindId::new(3);
    for fact in [
        Fact::WorkflowDefinitionPredecessor {
            relation_kind,
            lineage: Some(lineage),
            expected_definition: Some(definition),
            maximum_work_units: 32,
        },
        Fact::WorkflowDefinitionCurrent {
            relation_kind,
            lineage,
            expected_definition: definition,
            maximum_work_units: 32,
        },
        Fact::WorkflowInstanceCapacity {
            relation_kind,
            lineage,
            maximum_instances: 2,
            instances: vec![WorthQueryApplicationObservedRelation {
                relation_id: RelationId::new(partition, 7, 1),
                from: instance,
                to: lineage,
            }],
        },
    ] {
        assert_canonical_leaf(fact);
    }
}

fn assert_canonical_leaf(fact: Fact) {
    assert!(leaf(1, &fact).is_ok(), "canonical leaf refused {fact:?}");
}
