//! Exact pinned equality evidence follows the maintained bucket across payload edits.
use super::*;
use std::collections::BTreeSet;
use worth_foundational::facade::{
    ContractValidationInput, PortableAspectContractBasis, PortableAspectPatchOperation,
    PortableRecordAspectPatch, RelationDirection,
};
use worth_relational::facade::{
    config::CascadeDeletePolicy,
    history::RelationalDescriptiveTouch,
    indexes::{
        DerivedIndexBuildRequest, DerivedIndexDefinition, DerivedIndexId, DerivedIndexKind,
        DerivedIndexMaintenanceBudget,
    },
    read::RelationalRelationFieldLookup,
    runtime::{
        QueryCollectionScope, QueryPageWindow, QueryRelatedPolarity, QueryRelationFieldPredicate,
        QueryRowPredicate, RelationalQueryPlan,
    },
    storage::AuthoritativeFieldComparisonKey,
};
use worth_testkit_relational::aspect_storage::{
    aspect_field_locator, definition::relation_field_aspect, publications::string_aspect_value,
    AspectSchemaFixture,
};

fn registered_relation_index(
    execution: &ExecutionRequest<'_, '_>,
) -> (
    RelationalRuntime,
    CommitResult,
    [EntityId; 2],
    AspectFieldLocator,
    DerivedIndexId,
) {
    let runtime = AspectSchemaFixture::with_default_declared_aspects(
        CascadeDeletePolicy::CascadeDeleteRelations,
    )
    .build_runtime();
    let mut transaction = begin_main_transaction(&runtime);
    transaction
        .push_batch(
            WorkerIntentBatch::new("endpoints")
                .push(named("source", "source"))
                .push(named("destination", "destination")),
            execution.allocation_policy(),
        )
        .unwrap();
    let endpoints = transaction.commit(execution, &runtime).unwrap();
    let endpoints = changed_entities(&endpoints);
    let [source, destination] = endpoints.as_slice() else {
        panic!("the fixture creates exactly two endpoints");
    };
    let source = *source;
    let mut transaction = begin_main_transaction(&runtime);
    transaction
        .push_batch(
            WorkerIntentBatch::new("edge").push(MutationIntent::Create(CreateIntent::Relation(
                RelationSpec {
                    partition_id: PartitionId::main(),
                    kind_id: KindId(2),
                    client_key: ClientKey::raw("edge"),
                    source: EntityReference::Existing(source),
                    target: EntityReference::Existing(*destination),
                    fields: string_aspect_field_patch([(
                        aspect_key("label"),
                        field_key("label"),
                        "first",
                    )]),
                },
            ))),
            execution.allocation_policy(),
        )
        .unwrap();
    let created = transaction.commit(execution, &runtime).unwrap();
    let locator = aspect_field_locator(aspect_key("label"), field_key("label"));
    let index = runtime
        .index_authority()
        .register(DerivedIndexDefinition {
            index_id: DerivedIndexId(0),
            name: "pinned-relation-label".into(),
            kind: DerivedIndexKind::RelationField {
                field_locator: locator.clone(),
            },
            branch_scoped: false,
            unique_entity_kind: None,
        })
        .unwrap()
        .index_id;
    (runtime, created, [source, *destination], locator, index)
}

#[test]
fn pinned_relation_field_lookup_refuses_unbuilt_committed_generation() {
    let host = request();
    let execution = &ExecutionRequest::serial(&host);
    let (runtime, created, [source, _], locator, index) = registered_relation_index(execution);
    let pin = runtime
        .read_truth()
        .pin_read_capability(&created.snapshot, &[index], execution)
        .unwrap();
    let key = AuthoritativeFieldComparisonKey::from_aspect_value(&string_aspect_value("first"));
    let anchors = BTreeSet::from([source]);
    let scope = RelationalRelationFieldLookup {
        index,
        kind: KindId(2),
        locator: &locator,
        key: &key,
        direction: RelationDirection::Forward,
        anchors: &anchors,
    };

    assert_eq!(
        pin.lookup_relation_field(execution, scope, |_| Ok(()))
            .unwrap_err(),
        RelationalExecutionDenialCause::EquivalenceContractUnavailable,
    );
}

#[test]
fn pinned_relation_field_lookup_observes_payload_revision_and_keeps_historical_bucket() {
    let host = request();
    let execution = &worth_execution::ExecutionRequest::serial(&host);
    let (runtime, created, [source, _], locator, index) = registered_relation_index(execution);
    let edge = created
        .changed_records
        .iter()
        .find_map(|record| match record {
            RecordRef::Relation(edge) => Some(*edge),
            _ => None,
        })
        .unwrap();
    let branch_id = runtime.config().history.main_branch.clone();
    let build_request = |source_commit_id| DerivedIndexBuildRequest {
        source_commit_id,
        branch_id: branch_id.clone(),
        index_ids: vec![index],
    };
    assert!(runtime
        .index_authority()
        .build_for_commit(execution, build_request(created.commit.commit_id),)
        .failed_indexes
        .is_empty());
    let before = runtime
        .read_truth()
        .pin_read_capability(&created.snapshot, &[index], execution)
        .unwrap();
    let frontier = BTreeSet::from([source]);
    let lookup = |pin: &RelationalPinnedRead, label| {
        let key = AuthoritativeFieldComparisonKey::from_aspect_value(&string_aspect_value(label));
        let answer = pin
            .lookup_relation_field(
                execution,
                RelationalRelationFieldLookup {
                    index,
                    kind: KindId(2),
                    locator: &locator,
                    key: &key,
                    direction: RelationDirection::Forward,
                    anchors: &frontier,
                },
                |_| Ok(()),
            )
            .unwrap();
        assert!(answer.generation().is_some());
        answer
    };
    let initial = lookup(&before, "first");
    assert_eq!(initial.matches()[0].relation.relation_id, edge);
    assert!(lookup(&before, "second").matches().is_empty());

    let (_, contract) = relation_field_aspect(aspect_key("label"), field_key("label"));
    let patch = PortableRecordAspectPatch::new([PortableAspectPatchOperation::SetWhole {
        basis: PortableAspectContractBasis::from_contract(&contract),
        value: ContractValidationInput::Scalar(string_aspect_value("second")),
    }]);
    let mut transaction = begin_main_transaction(&runtime);
    transaction
        .push_batch(
            WorkerIntentBatch::new("update-edge-label").push(MutationIntent::Relation(
                RelationMutationIntent::ApplyAspectPatch(ApplyRelationAspectPatchIntent {
                    relation_id: edge,
                    aspect_patch: patch,
                }),
            )),
            execution.allocation_policy(),
        )
        .unwrap();
    let candidate = runtime
        .prepare_branch_transaction(execution, transaction)
        .unwrap();
    let old = AuthoritativeFieldComparisonKey::from_aspect_value(&string_aspect_value("first"));
    let new = AuthoritativeFieldComparisonKey::from_aspect_value(&string_aspect_value("second"));
    candidate.with_prepared_descriptive_touches(|graph| {
        let touches = graph.exact_touches().expect("ordinary field edit carries exact touches");
        assert!(touches.iter().any(|touch| matches!(touch,
            RelationalDescriptiveTouch::IndexMembership {
                index: touched, kind: KindId(2), old_key: Some(before), new_key: Some(after), ..
            } if *touched == index && before == &old && after == &new
        )));
        assert!(touches.iter().any(|touch| matches!(touch,
            RelationalDescriptiveTouch::FieldRevision {
                record: RecordRef::Relation(relation), aspect, path, ..
            } if *relation == edge && aspect == locator.aspect().aspect_key() && path == locator.field_path()
        )));
    }).unwrap();
    let RelationalPublicationOutcome::Performed(performed) = runtime
        .publication_port()
        .compare_and_publish(execution, candidate)
    else {
        panic!("the exact field edit performs");
    };
    let updated = runtime.settle_performed_publication(performed).unwrap();
    let (_, basis) = runtime
        .observe_branch(&runtime.main_branch_identity())
        .unwrap();
    runtime
        .index_authority()
        .refresh_for_basis(
            build_request(updated.commit.commit_id),
            &basis,
            Some(&created.snapshot),
            DerivedIndexMaintenanceBudget {
                maximum_work_units: Some(100_000),
                maximum_cold_record_slots: Some(0),
                maximum_derived_rows: Some(100),
            },
            execution,
        )
        .unwrap();
    let after = runtime
        .read_truth()
        .pin_read_capability(&updated.snapshot, &[index], execution)
        .unwrap();
    assert!(lookup(&after, "first").matches().is_empty());
    let rewritten = lookup(&after, "second");
    assert_eq!(rewritten.matches()[0].relation.relation_id, edge);
    assert_ne!(
        rewritten.matches()[0].field_revision,
        initial.matches()[0].field_revision
    );
    assert_eq!(lookup(&before, "first").matches(), initial.matches());
}

#[test]
fn edge_field_collection_filters_before_the_window_and_carries_the_bucket() {
    let host = request();
    let execution = &ExecutionRequest::serial(&host);
    let (runtime, created, [source, destination], locator, index) =
        registered_relation_index(execution);
    let report = runtime.index_authority().build_for_commit(
        execution,
        DerivedIndexBuildRequest {
            source_commit_id: created.commit.commit_id,
            branch_id: runtime.config().history.main_branch.clone(),
            index_ids: vec![index],
        },
    );
    assert!(report.failed_indexes.is_empty());
    let pin = runtime
        .read_truth()
        .pin_read_capability(&created.snapshot, &[index], execution)
        .unwrap();
    let value = string_aspect_value("first");
    let plan = |polarity| {
        let edge = QueryRelationFieldPredicate {
            max_related: None,
            index,
            relation_kind: KindId(2),
            locator: &locator,
            expected: &value,
            direction: RelationDirection::Forward,
            polarity,
            target_kind: KindId(1),
            target: Default::default(),
        };
        pin.execute_query_plan(
            RelationalQueryPlan {
                scope: QueryCollectionScope {
                    candidates: &[destination, source],
                    kind: KindId(1),
                    predicate: QueryRowPredicate::default(),
                    related: &[],
                    relation_fields: &[edge],
                },
                ordering: None,
                window: Some(QueryPageWindow {
                    after: None,
                    page_width: 1,
                }),
                admit_work: None,
            },
            execution,
        )
        .unwrap()
    };

    let included = plan(QueryRelatedPolarity::Exists);
    assert_eq!(
        included.rows().map(|row| row.entity).collect::<Vec<_>>(),
        [source]
    );
    assert_eq!(
        plan(QueryRelatedPolarity::NotExists)
            .rows()
            .map(|row| row.entity)
            .collect::<Vec<_>>(),
        [destination]
    );
    let [witness] = included.witness.relation_fields() else {
        panic!("expected the actual index observation");
    };
    assert_eq!(
        witness.lookup().anchors,
        &BTreeSet::from([source, destination])
    );
    assert!(witness.answer().generation().is_some());
    assert_eq!(witness.answer().matches()[0].relation.source, source);
    assert_eq!(
        witness.answer().matches()[0].counterpart_kind,
        Some(KindId(1))
    );
}
