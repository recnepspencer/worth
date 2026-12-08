//! Populated declared-aspect runtime driven through public validation and publication.
pub(super) use crate::index_retirement::release_test_commit_snapshot;
use crate::leased_preparation::ordinary_context::support::{
    aspect_key, field_key, main_basis, string_field_patch,
};
use worth_execution::ExecutionRequest;
use worth_relational::facade::{
    config::CascadeDeletePolicy,
    identity::{EntityId, KindId, PartitionId},
    mvcc::{
        BranchBoundRelationalTransaction, PreparedRelationalCommitCandidate,
        RelationalPublicationOutcome, RelationalTransactionIntent,
    },
    runtime::{RelationalRuntime, RelationalRuntimeApi},
    schema::{
        EntityKindRegistration, KindAspectContractDeclarations, RelationIntegrityDeclarations,
        RelationKindRegistration,
    },
    symbols::ClientKey,
    transactions::{
        CommitResult, CreateIntent, EntitySpec, MutationIntent, RecordRef, WorkerIntentBatch,
    },
};
use worth_testkit_relational::aspect_storage::AspectSchemaFixture;
use worth_testkit_relational::durable_medium::TestDurableMedium;

pub(super) fn runtime(untouched_kinds: u32, durable: bool) -> RelationalRuntime {
    let fixture = AspectSchemaFixture::with_default_declared_aspects(
        CascadeDeletePolicy::CascadeDeleteRelations,
    );
    let mut registry = fixture.build_registry();
    for kind in 0..untouched_kinds {
        registry = if kind % 2 == 0 {
            registry.register_entity_kind(EntityKindRegistration {
                kind_id: KindId(100 + kind),
                kind_name: format!("Untouched{kind}"),
                schema_id: fixture.schema_id.clone(),
                schema_version_id: fixture.schema_version_id,
                aspect_contract_declarations: KindAspectContractDeclarations::new(
                    fixture.entity_aspects.clone(),
                ),
            })
        } else {
            registry.register_relation_kind(RelationKindRegistration {
                kind_id: KindId(100 + kind),
                kind_name: format!("Untouched{kind}"),
                schema_id: fixture.schema_id.clone(),
                schema_version_id: fixture.schema_version_id,
                cross_context_policy: fixture.cross_context_policy,
                cascade_delete_policy: fixture.cascade_delete_policy,
                aspect_contract_declarations: KindAspectContractDeclarations::new(
                    fixture.relation_aspects.clone(),
                ),
                relation_integrity: RelationIntegrityDeclarations::default(),
            })
        }
        .unwrap();
    }
    let builder = RelationalRuntimeApi::builder().schema_registry(registry);
    if durable {
        builder.build_durable(TestDurableMedium::new().attachment())
    } else {
        builder.build()
    }
    .unwrap()
}

pub(super) fn transaction(runtime: &RelationalRuntime) -> BranchBoundRelationalTransaction {
    runtime
        .begin_branch_transaction(
            &main_basis(runtime),
            RelationalTransactionIntent::ordinary(),
        )
        .unwrap()
}

pub(super) fn entities(
    execution: &ExecutionRequest<'_, '_>,
    runtime: &RelationalRuntime,
    count: usize,
) -> Vec<EntityId> {
    let mut transaction = transaction(runtime);
    let mut batch = WorkerIntentBatch::new("scale-records");
    for ordinal in 0..count {
        batch = batch.push(MutationIntent::Create(CreateIntent::Entity(EntitySpec {
            partition_id: PartitionId::main(),
            kind_id: KindId(1),
            client_key: ClientKey::raw(format!("row-{ordinal}")),
            fields: string_field_patch(
                aspect_key("name"),
                field_key("name"),
                &format!("row-{ordinal}"),
            ),
        })));
    }
    transaction
        .push_batch(batch, execution.allocation_policy())
        .unwrap();
    let committed = transaction.commit(execution, runtime).unwrap();
    let ids = committed
        .changed_records
        .iter()
        .filter_map(|record| match record {
            RecordRef::Entity(id) => Some(*id),
            RecordRef::Relation(_) => None,
        })
        .collect();
    release_test_commit_snapshot(runtime, &committed);
    ids
}

pub(super) fn publish(
    execution: &ExecutionRequest<'_, '_>,
    runtime: &RelationalRuntime,
    candidate: PreparedRelationalCommitCandidate,
) -> CommitResult {
    let RelationalPublicationOutcome::Performed(performed) = runtime
        .publication_port()
        .compare_and_publish(execution, candidate)
    else {
        panic!("funded candidate publishes")
    };
    runtime
        .settlement_port()
        .settle_performed_publication(performed)
        .unwrap()
}
