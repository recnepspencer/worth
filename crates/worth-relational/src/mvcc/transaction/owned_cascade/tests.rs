use super::*;
use crate::facade::{
    config::{CascadeDeletePolicy, CrossContextPolicy},
    identity::{KindId, PartitionId},
    runtime::RelationalRuntimeApi,
    schema::{
        EndpointDeletionIntegrityDeclaration, EndpointDeletionIntegrityMode,
        KindAspectContractDeclarations, RelationIntegrityDeclarations, RelationKindRegistration,
        SchemaId, SchemaVersionId,
    },
    transactions::*,
};
use crate::tests::support::{
    create_entity, release_test_commit_snapshot, runtime_with_test_schema,
    test_owner_begin_transaction_for_main, test_owner_main_basis,
};

#[test]
fn expansion_refuses_unfunded_traversal_and_leaves_the_original_batch_intact() {
    let policy = crate::test_execution_policy::serial_request();
    let execution = &ExecutionRequest::serial(&policy);
    let registry = runtime_with_test_schema().config().schema.registry.clone();
    let owned = KindId(10);
    let registry = registry
        .register_relation_kind(RelationKindRegistration {
            kind_id: owned,
            kind_name: "owned-child".into(),
            schema_id: SchemaId("test".into()),
            schema_version_id: SchemaVersionId(1),
            cross_context_policy: CrossContextPolicy::AllowExplicit,
            cascade_delete_policy: CascadeDeletePolicy::CascadeDeleteRelations,
            aspect_contract_declarations: KindAspectContractDeclarations::default(),
            relation_integrity: RelationIntegrityDeclarations::new(
                Vec::new(),
                Vec::new(),
                Vec::new(),
                Vec::new(),
                vec![EndpointDeletionIntegrityDeclaration {
                    contract_id: "owned-child".into(),
                    mode: EndpointDeletionIntegrityMode::CascadeDeleteEntities,
                }],
            ),
        })
        .unwrap();
    let runtime = RelationalRuntimeApi::builder()
        .schema_registry(registry)
        .build()
        .unwrap();
    let owner = create_entity(execution, &runtime, "owner");
    let mut relations = WorkerIntentBatch::new("attach-owned-children");
    for ordinal in 0..32 {
        let key = format!("child-{ordinal}");
        let child = create_entity(execution, &runtime, &key);
        relations = relations.push(MutationIntent::Create(CreateIntent::Relation(
            RelationSpec {
                partition_id: PartitionId::main(),
                kind_id: owned,
                client_key: key.into(),
                source: EntityReference::Existing(child),
                target: EntityReference::Existing(owner),
                fields: AspectFieldPatch::default(),
            },
        )));
    }
    let mut link = test_owner_begin_transaction_for_main(&runtime);
    link.push_batch(relations, execution.allocation_policy())
        .unwrap();
    let linked = link.commit(execution, &runtime).unwrap();
    release_test_commit_snapshot(&runtime, &linked);

    let basis = test_owner_main_basis(&runtime).unwrap();
    let selected =
        crate::branch::root_selection::SelectedRelationalBranchState::from_admitted_basis(&basis);
    let read = SelectedRelationalBranchRead::in_round(&selected, &basis);
    let mut transaction = test_owner_begin_transaction_for_main(&runtime);
    transaction
        .push_batch(
            WorkerIntentBatch::new("retire-owner").push(MutationIntent::Entity(
                EntityMutationIntent::Delete(DeleteEntityIntent { entity_id: owner }),
            )),
            execution.allocation_policy(),
        )
        .unwrap();
    let budget = worth_execution::SerialMemoryBudget::new(Some(1_024));
    let tight = worth_execution::SerialRequest::from_memory(
        budget.clone(),
        worth_execution::CancellationToken::new(),
        None,
    );
    let denial = transaction
        .stage_owned_cascade(&ExecutionRequest::serial(&tight), &read)
        .unwrap_err();
    assert!(
        matches!(denial, TransactionCommitError::Execution { denial, .. }
        if matches!(denial.kind, CommitExecutionDenialKind::Cause(
            crate::execution::denial_cause::RelationalExecutionDenialCause::PolicyMemoryExhausted { .. }
        )))
    );
    assert_eq!(budget.charged_memory_bytes(), 0);
    assert_eq!(transaction.batches().len(), 1);
    transaction.stage_owned_cascade(execution, &read).unwrap();
    assert_eq!(transaction.batches()[1].intents.len(), 64);
}
