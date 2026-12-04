//! Branch transfers preserve carried identities and stage their full deletion closure.
use worth_execution::ExecutionRequest;
use worth_relational::facade::{
    config::{CascadeDeletePolicy, CrossContextPolicy},
    history::BranchId,
    identity::{EntityId, KindId, PartitionId},
    mvcc::{
        BranchBoundRelationalTransaction, RelationalTransactionIntent,
        RelationalTransactionStagingDenial,
    },
    runtime::{RelationalRuntime, RelationalRuntimeApi},
    schema::{
        EndpointDeletionIntegrityDeclaration, EndpointDeletionIntegrityMode,
        KindAspectContractDeclarations, RelationIntegrityDeclarations, RelationKindRegistration,
        SchemaId, SchemaVersionId,
    },
    symbols::ClientKey,
    transactions::*,
};
use worth_testkit_relational::{
    aspect_storage::publications::{changed_entities, release_test_commit_snapshot},
    durable_publication::{field_patch, memory_runtime},
    shared_relational_certification_test_execution_policy::serial_request,
};

use super::durable_publication::branch_history_publications::{
    changed_relations, create_entity_outcome_on_branch, fork,
};

mod cascade_funding;

fn begin(
    runtime: &RelationalRuntime,
    branch: &str,
    intent: RelationalTransactionIntent,
) -> BranchBoundRelationalTransaction {
    let identity = runtime.branch_identity(&BranchId(branch.into())).unwrap();
    let (_, basis) = runtime.observe_branch(&identity).unwrap();
    runtime.begin_branch_transaction(&basis, intent).unwrap()
}

/// Create `identity` on a branch that does not hold it.
fn carry(identity: EntityId, name: &str) -> WorkerIntentBatch {
    WorkerIntentBatch::new("carry").push(MutationIntent::Create(CreateIntent::Entity(EntitySpec {
        partition_id: identity.partition_id,
        kind_id: KindId(1),
        client_key: ClientKey::carried(&RecordRef::Entity(identity)),
        fields: field_patch("name", "name", name),
    })))
}

fn create(
    execution: &ExecutionRequest<'_, '_>,
    runtime: &RelationalRuntime,
    key: &str,
    branch: &str,
) -> EntityId {
    let outcome = create_entity_outcome_on_branch(execution, runtime, key, BranchId(branch.into()));
    let created = changed_entities(&outcome)[0];
    release_test_commit_snapshot(runtime, &outcome);
    created
}

#[test]
fn a_carried_record_keeps_its_identity_and_the_next_birth_takes_another() {
    let host = serial_request();
    let execution = &ExecutionRequest::serial(&host);
    let runtime = memory_runtime();
    create(execution, &runtime, "base", "main");
    fork(execution, &runtime, "side");
    let born = create(execution, &runtime, "born-aside", "side");

    let mut merging = begin(
        &runtime,
        "main",
        RelationalTransactionIntent::carrying_identities(),
    );
    merging
        .push_batch(carry(born, "born-aside"), execution.allocation_policy())
        .unwrap();
    let merged = merging.commit(execution, &runtime).unwrap();
    assert_eq!(changed_entities(&merged), [born]);
    release_test_commit_snapshot(&runtime, &merged);

    let next = create(execution, &runtime, "born-after", "main");
    let aside = create(execution, &runtime, "born-aside-after", "side");
    assert!(next != born && aside != born && aside != next);
}

#[test]
fn only_a_merge_carries_and_only_what_was_issued_and_is_not_held() {
    let host = serial_request();
    let execution = &ExecutionRequest::serial(&host);
    let runtime = memory_runtime();
    let held = create(execution, &runtime, "base", "main");
    fork(execution, &runtime, "side");
    let born = create(execution, &runtime, "born-aside", "side");

    let mut ordinary = begin(&runtime, "main", RelationalTransactionIntent::ordinary());
    let denied = ordinary.push_batch(carry(born, "stolen"), execution.allocation_policy());
    assert!(
        matches!(
            denied,
            Err(RelationalTransactionStagingDenial::CarriedIdentityAuthorityRequired { .. })
        ),
        "{denied:?}"
    );
    drop(ordinary);

    let never = EntityId::new(PartitionId::main(), 1 << 20, 1);
    let replaced = EntityId::new(
        born.partition_id,
        born.local_slot_value(),
        born.generation_value() + 1,
    );
    for refused in [held, never, replaced] {
        let mut merging = begin(
            &runtime,
            "main",
            RelationalTransactionIntent::carrying_identities(),
        );
        merging
            .push_batch(carry(refused, "refused"), execution.allocation_policy())
            .unwrap();
        let error = merging
            .commit(execution, &runtime)
            .expect_err("an identity not issued, or already held, is not carried");
        assert!(is_allocation_denied(&error), "{refused:?}: {error:?}");
    }
}

/// A branch that had an identity and retired it never has it again.
#[test]
fn an_identity_retired_on_the_same_branch_is_not_carried_back() {
    let host = serial_request();
    let execution = &ExecutionRequest::serial(&host);
    let runtime = memory_runtime();
    let born = create(execution, &runtime, "born", "main");
    let delete = WorkerIntentBatch::new("delete").push(MutationIntent::Entity(
        EntityMutationIntent::Delete(DeleteEntityIntent { entity_id: born }),
    ));
    let mut deleting = begin(&runtime, "main", RelationalTransactionIntent::ordinary());
    deleting
        .push_batch(delete, execution.allocation_policy())
        .unwrap();
    let deleted = deleting.commit(execution, &runtime).unwrap();
    release_test_commit_snapshot(&runtime, &deleted);

    let mut merging = begin(
        &runtime,
        "main",
        RelationalTransactionIntent::carrying_identities(),
    );
    merging
        .push_batch(carry(born, "again"), execution.allocation_policy())
        .unwrap();
    let error = merging
        .commit(execution, &runtime)
        .expect_err("a retired identity is not issued twice");
    assert!(is_allocation_denied(&error), "{error:?}");
    let next = create(execution, &runtime, "next", "main");
    assert_ne!(next, born);
}

fn owned_cascade_runtime(owned: KindId, forbid: bool) -> RelationalRuntime {
    use EndpointDeletionIntegrityMode as Mode;
    let contracts = [("cascade", Mode::CascadeDeleteEntities)]
        .into_iter()
        .chain(forbid.then_some(("restrict", Mode::RejectDeleteWithLiveRelations)))
        .map(|(id, mode)| EndpointDeletionIntegrityDeclaration {
            contract_id: id.into(),
            mode,
        })
        .collect();
    let registry = worth_testkit_relational::durable_publication::schema()
        .register_relation_kind(RelationKindRegistration {
            kind_id: owned,
            kind_name: "test.owned".into(),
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
                contracts,
            ),
        })
        .unwrap();
    RelationalRuntimeApi::builder()
        .schema_registry(registry)
        .build()
        .unwrap()
}

#[test]
fn carrying_identities_requires_an_explicit_owned_cascade() {
    let host = serial_request();
    let execution = &ExecutionRequest::serial(&host);
    let owned = KindId(3);
    let runtime = owned_cascade_runtime(owned, false);
    let owner = create(execution, &runtime, "owner", "main");
    let child = create(execution, &runtime, "child", "main");
    let mut setup = begin(&runtime, "main", RelationalTransactionIntent::ordinary());
    setup
        .push_batch(
            WorkerIntentBatch::new("own child").push(MutationIntent::Create(
                CreateIntent::Relation(RelationSpec {
                    partition_id: PartitionId::main(),
                    kind_id: owned,
                    client_key: "child-owner".into(),
                    source: EntityReference::Existing(child),
                    target: EntityReference::Existing(owner),
                    fields: AspectFieldPatch::default(),
                }),
            )),
            execution.allocation_policy(),
        )
        .unwrap();
    let linked = setup.commit(execution, &runtime).unwrap();
    let edge = changed_relations(&linked)[0];
    release_test_commit_snapshot(&runtime, &linked);

    let delete = |entity_id| {
        MutationIntent::Entity(EntityMutationIntent::Delete(DeleteEntityIntent {
            entity_id,
        }))
    };
    let owner_only = || WorkerIntentBatch::new("remove owner").push(delete(owner));
    let transfer = |batch| {
        let mut transaction = begin(
            &runtime,
            "main",
            RelationalTransactionIntent::carrying_identities(),
        );
        transaction
            .push_batch(batch, execution.allocation_policy())
            .unwrap();
        transaction.commit(execution, &runtime)
    };

    let refused =
        transfer(owner_only()).expect_err("the transfer must stage its entire owned cascade");
    assert!(
        matches!(&refused, TransactionCommitError::Conflict { error, .. }
            if matches!(error.class, ConflictClass::DeletionRestricted { child: blocked_child, blocking_relation, relation_kind_id }
                if blocked_child == child && blocking_relation == edge && relation_kind_id == owned)),
        "{refused:?}"
    );
    let mut ordinary = begin(&runtime, "main", RelationalTransactionIntent::ordinary());
    ordinary
        .push_batch(owner_only(), execution.allocation_policy())
        .unwrap();
    ordinary
        .validate(execution, &runtime)
        .expect("an ordinary transaction may expand the same owner-only body");

    let committed = transfer(
        owner_only()
            .push(delete(child))
            .push(MutationIntent::Relation(RelationMutationIntent::Delete(
                DeleteRelationIntent { relation_id: edge },
            ))),
    )
    .unwrap();
    let entities = changed_entities(&committed);
    assert_eq!(entities.len(), 2);
    assert!(entities.contains(&owner) && entities.contains(&child));
    assert_eq!(changed_relations(&committed), [edge]);
    release_test_commit_snapshot(&runtime, &committed);
}

fn is_allocation_denied(error: &TransactionCommitError) -> bool {
    matches!(
        error,
        TransactionCommitError::Conflict { error, .. }
            if matches!(error.class, ConflictClass::RecordAllocationDenied { .. })
    )
}

#[test]
fn every_live_endpoint_contract_governs_implicit_cascade_deletion() {
    use worth_dst::{DstRunner, Seed, Spec};
    let host = serial_request();
    let execution = &ExecutionRequest::serial(&host);
    let owned = KindId(3);
    let runtime = owned_cascade_runtime(owned, true);
    let entities = [
        create(execution, &runtime, "owner", "main"),
        create(execution, &runtime, "child", "main"),
    ];
    let mut setup = begin(&runtime, "main", RelationalTransactionIntent::ordinary());
    setup
        .push_batch(
            WorkerIntentBatch::new("own child").push(MutationIntent::Create(
                CreateIntent::Relation(RelationSpec {
                    partition_id: PartitionId::main(),
                    kind_id: owned,
                    client_key: "child-owner".into(),
                    source: EntityReference::Existing(entities[1]),
                    target: EntityReference::Existing(entities[0]),
                    fields: AspectFieldPatch::default(),
                }),
            )),
            execution.allocation_policy(),
        )
        .unwrap();
    let linked = setup.commit(execution, &runtime).unwrap();
    let edge = changed_relations(&linked)[0];
    release_test_commit_snapshot(&runtime, &linked);
    for seed in 0..256 {
        DstRunner::run(&Spec::new(Seed::new(seed), 1_700_000_000, 1), |_, run| {
            let mut transaction = begin(&runtime, "main", RelationalTransactionIntent::ordinary());
            let staged = if run.rng().pick(&[false, true]) {
                WorkerIntentBatch::new("retire owner")
            } else {
                WorkerIntentBatch::new("retire overlapping roots").push(MutationIntent::Entity(
                    EntityMutationIntent::Delete(DeleteEntityIntent { entity_id: entities[1] }),
                ))
            };
            transaction.push_batch(staged.push(MutationIntent::Entity(
                EntityMutationIntent::Delete(DeleteEntityIntent { entity_id: entities[0] }),
            )), execution.allocation_policy()).unwrap();
            let refusal = transaction.validate(execution, &runtime).unwrap_err();
            assert!(matches!(refusal, TransactionCommitError::Conflict { error, .. }
                if matches!(error.class, ConflictClass::DeletionRestricted { child, blocking_relation, .. }
                    if child == entities[1] && blocking_relation == edge)), "seed {seed}");
            Ok::<_, std::convert::Infallible>(())
        }).unwrap();
    }
}
