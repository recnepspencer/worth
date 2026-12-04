//! The transaction admits cascade backing through the caller's request.
use super::{begin, create, owned_cascade_runtime};
use worth_execution::{CancellationToken, ExecutionRequest, SerialMemoryBudget, SerialRequest};
use worth_foundational::allocation_layout::{copied_str_bytes, vec_bytes};
use worth_relational::facade::{
    identity::{KindId, PartitionId},
    mvcc::RelationalTransactionIntent,
    transactions::*,
};
use worth_testkit_relational::{
    aspect_storage::publications::{changed_entities, release_test_commit_snapshot},
    shared_relational_certification_test_execution_policy::serial_request,
};

#[test]
fn an_unfunded_cascade_batch_refuses_before_publication_and_releases_backing() {
    const CHILDREN: usize = 512;
    let policy = serial_request();
    let execution = &ExecutionRequest::serial(&policy);
    let owned = KindId(3);
    let runtime = owned_cascade_runtime(owned, false);
    let owner = create(execution, &runtime, "owner", "main");
    let unrelated = create(execution, &runtime, "unrelated", "main");
    let mut relations = WorkerIntentBatch::new("attach-owned-children");
    for ordinal in 0..CHILDREN {
        let key = format!("child-{ordinal}");
        let child = create(execution, &runtime, &key, "main");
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
    let mut link = begin(&runtime, "main", RelationalTransactionIntent::ordinary());
    link.push_batch(relations, execution.allocation_policy())
        .unwrap();
    let linked = link.commit(execution, &runtime).unwrap();
    release_test_commit_snapshot(&runtime, &linked);

    let stage = |entity_id| {
        let mut transaction = begin(&runtime, "main", RelationalTransactionIntent::ordinary());
        transaction
            .push_batch(
                WorkerIntentBatch::new("retire-owner").push(MutationIntent::Entity(
                    EntityMutationIntent::Delete(DeleteEntityIntent { entity_id }),
                )),
                execution.allocation_policy(),
            )
            .unwrap();
        transaction
    };
    let identity = runtime.main_branch_identity();
    let before = runtime.observe_branch(&identity).unwrap().0;
    let expanded_bytes = vec_bytes::<MutationIntent>(2 * CHILDREN).unwrap()
        + copied_str_bytes("relational-owned-cascade");
    let ceiling = u64::try_from(expanded_bytes).unwrap() - 1;
    let budget = SerialMemoryBudget::new(Some(ceiling));
    let tight = SerialRequest::from_memory(budget.clone(), CancellationToken::new(), None);
    let limited = &ExecutionRequest::serial(&tight);
    let proposal = stage(unrelated).validate(limited, &runtime).unwrap();
    drop(proposal);
    assert_eq!(budget.charged_memory_bytes(), 0);
    let denial = stage(owner).validate(limited, &runtime).unwrap_err();
    assert!(
        matches!(denial, TransactionCommitError::Execution { ref denial, .. }
            if matches!(denial.kind, CommitExecutionDenialKind::Cause(
                RelationalExecutionDenialCause::PolicyMemoryExhausted { requested, admitted, .. }
            ) if requested > admitted)),
        "{denial:?}"
    );
    assert_eq!(budget.charged_memory_bytes(), 0);
    assert_eq!(runtime.observe_branch(&identity).unwrap().0, before);
    let retired = stage(owner).commit(execution, &runtime).unwrap();
    assert_eq!(changed_entities(&retired).len(), CHILDREN + 1);
    assert_eq!(super::changed_relations(&retired).len(), CHILDREN);
    release_test_commit_snapshot(&runtime, &retired);
}
