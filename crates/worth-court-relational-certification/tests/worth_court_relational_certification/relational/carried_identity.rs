//! A merge creates a record under the identity another branch was issued, and
//! nothing else may.
use worth_execution::ExecutionRequest;
use worth_relational::facade::{
    history::BranchId,
    identity::{EntityId, KindId, PartitionId},
    mvcc::{
        BranchBoundRelationalTransaction, RelationalTransactionIntent,
        RelationalTransactionStagingDenial,
    },
    runtime::RelationalRuntime,
    symbols::ClientKey,
    transactions::*,
};
use worth_testkit_relational::{
    aspect_storage::publications::{changed_entities, release_test_commit_snapshot},
    durable_publication::{field_patch, memory_runtime},
    shared_relational_certification_test_execution_policy::serial_request,
};

use super::durable_publication::branch_history_publications::{
    create_entity_outcome_on_branch, fork,
};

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

fn is_allocation_denied(error: &TransactionCommitError) -> bool {
    matches!(
        error,
        TransactionCommitError::Conflict { error, .. }
            if matches!(error.class, ConflictClass::RecordAllocationDenied { .. })
    )
}
