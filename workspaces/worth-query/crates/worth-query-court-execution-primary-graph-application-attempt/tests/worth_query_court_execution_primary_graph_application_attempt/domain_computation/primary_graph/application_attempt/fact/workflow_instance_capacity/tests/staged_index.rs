//! A staged field change removes a committed equality-index match.
use super::*;
use worth_foundational::facade::{
    AspectBinding, AspectFieldLocator, AspectIdentity, AspectKey, AspectValue, CanonicalFieldPath,
    FieldKey, LocatorAuthority, ScalarAspectType, aspects,
};
use worth_query_execution::court_doors_for_test::domain_computation::primary_graph::application_attempt::fact::indexed_entity_selection::observe_indexed_entity_selection;
use worth_relational::facade::{
    indexes::{DerivedIndexBuildRequest, DerivedIndexDefinition, DerivedIndexId, DerivedIndexKind},
    mvcc::RelationalTransactionIntent,
    schema::DeclaredAspectContractBinding,
    transactions::{EntityMutationIntent, UpdateEntityFieldsIntent},
};

#[test]
fn applied_selection_uses_the_staged_field_delta() {
    let host = worth_query_testkit_execution_primary_graph_application_attempt_2::test_request_policy::serial_request();
    let execution = &worth_execution::ExecutionRequest::serial(&host);
    let locator = locator();
    let runtime = indexed_runtime();
    let created = CreatedEntityRef {
        partition_id: PartitionId::main(),
        kind_id: NODE,
        client_key: ClientKey::raw("subject"),
    };
    let born = commit(
        execution,
        &runtime,
        "birth",
        [MutationIntent::Create(CreateIntent::Entity(EntitySpec {
            partition_id: created.partition_id,
            kind_id: created.kind_id,
            client_key: created.client_key.clone(),
            fields: AspectFieldPatch::from_locator(locator.clone(), AspectValue::UInt64(7)),
        }))],
    );
    let entity = born.created_entity(&created).unwrap();
    let index = runtime
        .index_authority()
        .register(DerivedIndexDefinition {
            index_id: DerivedIndexId(79),
            name: "indexed-value".into(),
            kind: DerivedIndexKind::EntityField {
                field_locator: locator.clone(),
            },
            branch_scoped: false,
            unique_entity_kind: None,
        })
        .unwrap();
    let build = runtime.index_authority().build_for_commit(
        execution,
        DerivedIndexBuildRequest {
            source_commit_id: born.envelope().commit.commit_id,
            branch_id: born.snapshot.branch_id().clone(),
            index_ids: vec![index.index_id],
        },
    );
    assert!(build.failed_indexes.is_empty());
    let fact = observe_indexed_entity_selection(
        &runtime,
        execution,
        &born.snapshot,
        index.index_id,
        NODE,
        locator.clone(),
        AspectValue::UInt64(7),
        2,
    )
    .unwrap();
    let basis = runtime
        .admit_branch_basis(&runtime.main_branch_identity())
        .unwrap();
    let mut transaction = runtime
        .begin_branch_transaction(&basis, RelationalTransactionIntent::ordinary())
        .unwrap();
    transaction
        .push_batch(
            WorkerIntentBatch::new("rewritten value").push(MutationIntent::Entity(
                EntityMutationIntent::UpdateFields(UpdateEntityFieldsIntent {
                    entity_id: entity,
                    fields: AspectFieldPatch::from_locator(locator, AspectValue::UInt64(8)).into(),
                }),
            )),
            execution.allocation_policy(),
        )
        .unwrap();
    runtime
        .with_validated_staged_read(execution, &mut transaction, &mut |applied| {
            assert!(fact
                .comparison_in_image(&runtime, execution, &born.snapshot, None)
                .unwrap());
            assert!(!fact
                .comparison_in_image(&runtime, execution, &born.snapshot, Some(applied))
                .unwrap());
        })
        .unwrap();
}

fn locator() -> AspectFieldLocator {
    AspectFieldLocator::new(
        LocatorAuthority::Planned,
        AspectKey::new("selection").unwrap(),
        CanonicalFieldPath::single(FieldKey::new("value").unwrap()),
    )
}

fn indexed_runtime() -> RelationalRuntime {
    let registry = RelationalSchemaRegistry::new()
        .register_entity_kind(EntityKindRegistration {
            kind_id: NODE,
            kind_name: "indexed".into(),
            schema_id: SchemaId("staged-index-selection".into()),
            schema_version_id: SchemaVersionId(1),
            aspect_contract_declarations: KindAspectContractDeclarations::new(vec![
                DeclaredAspectContractBinding {
                    binding: AspectBinding::EntityField {
                        field: FieldKey::new("value").unwrap(),
                    },
                    contract: aspects()
                        .contract()
                        .for_key(AspectKey::new("selection").unwrap())
                        .identified_by(AspectIdentity(7001))
                        .at_revision(aspects().vocabulary().revision(1))
                        .scalar(ScalarAspectType::UInt64),
                },
            ]),
        })
        .unwrap();
    RelationalRuntimeApi::builder()
        .schema_registry(registry)
        .build()
        .unwrap()
}
