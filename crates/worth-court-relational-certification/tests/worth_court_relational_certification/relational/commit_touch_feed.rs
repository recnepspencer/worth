use super::durable_publication::branch_history_publications::fork;
use super::proposal_records::create_relation;
use worth_execution::{CancellationSource, ExecutionRequest, SerialMemoryBudget, SerialRequest};
use worth_relational::facade::{
    history::BranchId,
    identity::{EntityId, KindId, PartitionId},
    mvcc::RelationalTransactionIntent,
    publication::{CommitTouchInterest, CommitTouchWindow, RelationMembership},
    transactions::{
        CreateIntent, EntityReference, MutationIntent, RelationSpec,
        RelationalExecutionDenialCause as Denial, WorkerIntentBatch,
    },
};
use worth_testkit_relational::{
    aspect_storage::publications::release_test_commit_snapshot,
    durable_publication::{field_patch, memory_runtime},
    ordinary_records::create_entity,
    shared_relational_certification_test_execution_policy::serial_request,
};

#[test]
fn positions_page_exact_endpoint_pairs_across_interleaved_branches() {
    let host = serial_request();
    let execution = &ExecutionRequest::serial(&host);
    let runtime = memory_runtime();
    let from = create_entity(execution, &runtime, "from");
    let to = create_entity(execution, &runtime, "to");
    let sibling = BranchId("sibling-touch".into());
    fork(execution, &runtime, &sibling.0);
    let feed = runtime.publication().commit_touches();
    let start = feed.latest_position();
    create_relation(execution, &runtime, from, to, "main-edge");
    let main_position = feed.latest_position();
    create_relation(execution, &runtime, to, from, "reverse-edge");
    let (_, basis) = runtime
        .observe_branch(&runtime.branch_identity(&sibling).unwrap())
        .unwrap();
    let mut transaction = runtime
        .begin_branch_transaction(&basis, RelationalTransactionIntent::ordinary())
        .unwrap();
    transaction
        .push_batch(
            WorkerIntentBatch::new("sibling-edge").push(MutationIntent::Create(
                CreateIntent::Relation(RelationSpec {
                    partition_id: PartitionId::main(),
                    kind_id: KindId(2),
                    client_key: "sibling-edge".into(),
                    source: EntityReference::Existing(from),
                    target: EntityReference::Existing(to),
                    fields: field_patch("label", "label", "sibling"),
                }),
            )),
            execution.allocation_policy(),
        )
        .unwrap();
    let authored = transaction.commit(execution, &runtime).unwrap();
    release_test_commit_snapshot(&runtime, &authored);
    let latest = feed.latest_position();
    assert!(start < main_position && main_position < latest);
    assert_eq!(feed.position_of(authored.commit.commit_id), latest);
    let window = CommitTouchWindow {
        branch: None,
        after: start,
        through: latest,
        maximum_commits: 1,
        interest: CommitTouchInterest::RelationMembership(RelationMembership(KindId(2), from, to)),
    };
    let first = feed
        .touched_commits_after(execution, CommitTouchWindow { ..window })
        .unwrap();
    assert_eq!(Some(first.commits()[0].position), main_position);
    assert!(first.work_remaining);
    assert!(!first.caught_up_to_latest);
    let second = feed
        .touched_commits_after(
            execution,
            CommitTouchWindow {
                after: first.next_cursor,
                ..window
            },
        )
        .unwrap();
    assert_eq!(second.commits()[0].commit, authored.commit.commit_id);
    assert_eq!(second.commits().len(), 1);
    assert!(second.caught_up_to_latest);
    let filtered = feed
        .touched_commits_after(
            execution,
            CommitTouchWindow {
                branch: Some(&sibling),
                ..window
            },
        )
        .unwrap();
    assert_eq!(filtered.commits().len(), 1);
    assert_eq!(filtered.commits()[0].commit, authored.commit.commit_id);
    let recycled = EntityId::new(
        to.partition_id,
        to.local_slot_value(),
        to.generation_value() + 1,
    );
    let absent = feed
        .touched_commits_after(
            execution,
            CommitTouchWindow {
                interest: CommitTouchInterest::RelationMembership(RelationMembership(
                    KindId(2),
                    from,
                    recycled,
                )),
                ..window
            },
        )
        .unwrap();
    assert!(absent.commits().is_empty());
    assert_eq!(absent.next_cursor, latest);

    let cancellation = CancellationSource::new();
    cancellation.cancel();
    let cancelled = host.clone().with_cancellation(cancellation.token());
    assert_eq!(
        feed.touched_commits_after(
            &ExecutionRequest::serial(&cancelled),
            CommitTouchWindow { ..window }
        )
        .err(),
        Some(Denial::Cancelled)
    );
    let empty = SerialRequest::from_memory(
        SerialMemoryBudget::new(Some(0)),
        CancellationSource::new().token(),
        None,
    );
    assert!(matches!(
        feed.touched_commits_after(&ExecutionRequest::serial(&empty), window)
            .err(),
        Some(Denial::PolicyMemoryExhausted { .. })
    ));
}
