//! Native field authoring through commit admission and published state.
use super::*;
mod retained_key_backing;
use worth_foundational::facade::{
    aspects, AbsenceLaw, AspectBinding, AspectEquivalenceBasis, AspectEvolutionPolicy,
    AspectIdentity, AspectMaskContract, ScalarAspectType,
};
use worth_relational::facade::{
    indexes::DerivedIndexId,
    runtime::{InvariantCatalog, InvariantRegistration, InvariantRule, RelationalRuntimeApi},
    schema::DeclaredAspectContractBinding,
};
use worth_testkit_relational::aspect_storage::{
    entity_field_aspect, publications::string_aspect_field_patch, AspectSchemaFixture,
};

fn world() -> RelationalRuntime {
    let shape = aspects()
        .struct_fields()
        .required("title", ScalarAspectType::String)
        .required("owner", ScalarAspectType::String)
        .optional("status", ScalarAspectType::String)
        .finish()
        .unwrap();
    let summary = aspects()
        .contract()
        .for_key(aspect_key("summary"))
        .identified_by(AspectIdentity(910))
        .at_revision(aspects().vocabulary().revision(1))
        .struct_with(
            shape,
            AspectMaskContract::struct_fields(),
            AbsenceLaw::Optional,
            AspectEquivalenceBasis::ExactCanonicalValue,
            AspectEvolutionPolicy::Frozen,
        );
    let fixture = AspectSchemaFixture {
        entity_aspects: vec![
            entity_field_aspect(aspect_key("name"), field_key("name")),
            DeclaredAspectContractBinding {
                binding: AspectBinding::EntityField {
                    field: field_key("summary"),
                },
                contract: summary,
            },
        ],
        ..Default::default()
    };
    let runtime = RelationalRuntimeApi::builder()
        .schema_registry(fixture.build_registry())
        .invariant_catalog(InvariantCatalog {
            registrations: vec![InvariantRegistration::commit_boundary_blocking(
                InvariantRule::unique_entity_aspect_field(
                    KindId(1),
                    DerivedIndexId(1),
                    aspect_key("summary"),
                    field_key("status"),
                ),
            )],
        })
        .build()
        .unwrap();
    assert_eq!(
        register_summary_index(&runtime, KindId(1), "status"),
        DerivedIndexId(1)
    );
    runtime
}

fn commit(
    execution: &ExecutionRequest<'_, '_>,
    runtime: &RelationalRuntime,
    intents: impl IntoIterator<Item = MutationIntent>,
) -> Result<CommitResult, TransactionCommitError> {
    let mut txn = begin_main_transaction(runtime);
    txn.push_batch(
        intents.into_iter().fold(
            WorkerIntentBatch::new("field-authoring"),
            WorkerIntentBatch::push,
        ),
        execution.allocation_policy(),
    )
    .unwrap();
    txn.commit(execution, runtime)
}

fn create(
    execution: &ExecutionRequest<'_, '_>,
    runtime: &RelationalRuntime,
    name: &str,
) -> EntityId {
    let birth = MutationIntent::Create(CreateIntent::Entity(EntitySpec {
        partition_id: PartitionId::main(),
        kind_id: KindId(1),
        client_key: ClientKey::raw(name),
        fields: string_aspect_field_patch([(aspect_key("name"), field_key("name"), name)]),
    }));
    let result = commit(execution, runtime, [birth]).unwrap();
    let RecordRef::Entity(id) = result.changed_records[0] else {
        panic!("entity birth")
    };
    runtime
        .snapshots()
        .release_snapshot(&result.snapshot)
        .unwrap();
    id
}

fn sets(values: &[(&str, &str)]) -> AspectFieldPatch {
    string_aspect_field_patch(
        values
            .iter()
            .map(|(field, value)| (aspect_key("summary"), field_key(field), *value)),
    )
}

fn patch(entity_id: EntityId, fields: FieldAuthoringPatch) -> MutationIntent {
    MutationIntent::Entity(EntityMutationIntent::UpdateFields(
        UpdateEntityFieldsIntent { entity_id, fields },
    ))
}

fn set(entity: EntityId, values: &[(&str, &str)]) -> MutationIntent {
    patch(
        entity,
        FieldAuthoringPatch {
            field_sets: sets(values),
            mode: AspectMutationMode::UpsertOptionalOrNoopClear,
            ..Default::default()
        },
    )
}

fn clear_field(entity: EntityId) -> MutationIntent {
    patch(
        entity,
        FieldAuthoringPatch {
            field_clears: vec![planned_single_field_locator(
                aspect_key("summary"),
                field_key("status"),
            )],
            mode: AspectMutationMode::UpsertOptionalOrNoopClear,
            ..Default::default()
        },
    )
}

fn clear_aspect(entity: EntityId) -> MutationIntent {
    patch(
        entity,
        FieldAuthoringPatch {
            aspect_clears: vec![aspect_key("summary")],
            mode: AspectMutationMode::UpsertOptionalOrNoopClear,
            ..Default::default()
        },
    )
}

fn summary(
    execution: &ExecutionRequest<'_, '_>,
    runtime: &RelationalRuntime,
    entity: EntityId,
) -> Option<StructAspectValue> {
    let snapshot = admitted_snapshot(runtime);
    let read = runtime
        .read_truth()
        .read_snapshot(&snapshot, execution)
        .unwrap()
        .unwrap();
    let value = read
        .get_entity(entity)
        .unwrap()
        .authoritative_aspect_state
        .as_ref()
        .and_then(|state| state.get(&aspect_key("summary")))
        .map(|value| {
            let ContractValidatedAspectValueView::Struct(value) = value.view() else {
                panic!("summary struct")
            };
            value.clone()
        });
    drop(read);
    runtime.snapshots().release_snapshot(&snapshot).unwrap();
    value
}

#[test]
fn absent_optional_parent_accepts_only_complete_upserts_and_noop_clears() {
    let host = serial_request();
    let execution = &ExecutionRequest::serial(&host);
    let runtime = world();
    let entity = create(execution, &runtime, "one");

    for intent in [clear_field(entity), clear_aspect(entity)] {
        let noop = commit(execution, &runtime, [intent]).unwrap();
        assert!(noop.patch().is_empty());
        assert!(noop.changed_records.is_empty());
        assert!(summary(execution, &runtime, entity).is_none());
    }
    let strict = patch(
        entity,
        FieldAuthoringPatch::from(sets(&[("title", "t"), ("owner", "o")])),
    );
    let incomplete = set(entity, &[("title", "t")]);
    for intent in [strict, incomplete] {
        assert!(matches!(
            commit(execution, &runtime, [intent]),
            Err(TransactionCommitError::Conflict { error, .. })
                if matches!(error.class, ConflictClass::RecordAspectPatchDenied { .. })
        ));
        assert!(summary(execution, &runtime, entity).is_none());
    }

    let inserted = commit(
        execution,
        &runtime,
        [set(entity, &[("title", "t"), ("owner", "o")])],
    )
    .unwrap();
    assert_eq!(
        inserted.patch()[0].authoritative_changed_aspects(),
        vec![aspect_key("summary")]
    );
    assert_eq!(
        summary(execution, &runtime, entity)
            .unwrap()
            .get(&field_key("owner")),
        Some(&AspectValue::String("o".into()))
    );
}

#[test]
fn optional_field_and_aspect_clears_release_held_unique_keys_in_the_same_commit() {
    let host = serial_request();
    let execution = &ExecutionRequest::serial(&host);
    let runtime = world();
    let first = create(execution, &runtime, "first");
    let second = create(execution, &runtime, "second");
    commit(
        execution,
        &runtime,
        [
            set(
                first,
                &[("title", "first"), ("owner", "a"), ("status", "exclusive")],
            ),
            set(second, &[("title", "second"), ("owner", "b")]),
        ],
    )
    .unwrap();

    commit(
        execution,
        &runtime,
        [set(second, &[("status", "exclusive")]), clear_field(first)],
    )
    .unwrap();
    assert!(summary(execution, &runtime, first)
        .unwrap()
        .get(&field_key("status"))
        .is_none());
    assert_eq!(
        summary(execution, &runtime, second)
            .unwrap()
            .get(&field_key("status")),
        Some(&AspectValue::String("exclusive".into()))
    );

    commit(
        execution,
        &runtime,
        [set(first, &[("status", "exclusive")]), clear_aspect(second)],
    )
    .unwrap();
    assert!(summary(execution, &runtime, second).is_none());
    assert_eq!(
        summary(execution, &runtime, first)
            .unwrap()
            .get(&field_key("status")),
        Some(&AspectValue::String("exclusive".into()))
    );
}

#[test]
fn same_entity_fragments_compose_before_presence_validation_and_refuse_overlaps() {
    let host = serial_request();
    let execution = &ExecutionRequest::serial(&host);
    let runtime = world();
    let first = create(execution, &runtime, "first");
    let second = create(execution, &runtime, "second");

    let result = commit(
        execution,
        &runtime,
        [
            set(first, &[("title", "first")]),
            set(second, &[("title", "second"), ("owner", "b")]),
            set(first, &[("owner", "a")]),
            patch(
                first,
                string_aspect_field_patch([(aspect_key("name"), field_key("name"), "updated")])
                    .into(),
            ),
        ],
    )
    .unwrap();
    assert_eq!(result.changed_records.len(), 2);
    let value = summary(execution, &runtime, first).unwrap();
    assert_eq!(
        value.get(&field_key("title")),
        Some(&AspectValue::String("first".into()))
    );
    assert_eq!(
        value.get(&field_key("owner")),
        Some(&AspectValue::String("a".into()))
    );

    let assign = || set(first, &[("status", "exclusive")]);
    let delete = MutationIntent::Entity(EntityMutationIntent::Delete(DeleteEntityIntent {
        entity_id: first,
    }));
    for conflicting in [assign(), clear_field(first), clear_aspect(first), delete] {
        assert!(matches!(
            commit(execution, &runtime, [assign(), conflicting]),
            Err(TransactionCommitError::Conflict { error, .. })
                if matches!(error.class, ConflictClass::ConflictingIntent { target: ExistingRecordTarget::Entity(id) } if id == first)
        ));
        assert_eq!(summary(execution, &runtime, first), Some(value.clone()));
    }
}

#[test]
fn optional_upserts_hold_their_unique_claim_through_commit_head_admission() {
    use worth_relational::facade::mvcc::{
        RelationalPublicationDenial, RelationalPublicationOutcome,
    };
    let host = serial_request();
    let execution = &ExecutionRequest::serial(&host);
    let runtime = world();
    let first = create(execution, &runtime, "first");
    let second = create(execution, &runtime, "second");
    let prepare = |entity| {
        let mut txn = begin_main_transaction(&runtime);
        txn.push_batch(
            WorkerIntentBatch::new("upsert").push(set(
                entity,
                &[("title", "t"), ("owner", "o"), ("status", "contested")],
            )),
            execution.allocation_policy(),
        )
        .unwrap();
        let valid = txn.validate(execution, &runtime).unwrap();
        runtime
            .prepare_validated_proposal(execution, valid)
            .unwrap()
    };
    let a = prepare(first);
    let b = prepare(second);
    let publisher = runtime.publication_port();
    let RelationalPublicationOutcome::Performed(a) = publisher.compare_and_publish(execution, a)
    else {
        panic!("the first candidate must publish the shared key");
    };
    runtime.settle_performed_publication(a).unwrap();
    assert!(matches!(
        publisher.compare_and_publish(execution, b),
        RelationalPublicationOutcome::Denied(RelationalPublicationDenial::UniqueFieldConflict(_)),
    ));
    assert!(summary(execution, &runtime, second).is_none());
}
