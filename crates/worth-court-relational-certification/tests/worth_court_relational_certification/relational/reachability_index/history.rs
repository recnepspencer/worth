//! The closure is versioned with every root through the ordinary derived-
//! index lifecycle: a retained historical snapshot keeps reading the closure
//! of its own commit, a fork carries the source's generation and then
//! diverges per branch, and recovery from a checkpoint plus its journal tail
//! serves the same closure the producer kept.
use worth_execution::ExecutionRequest;
use worth_relational::facade::history::BranchId;
use worth_relational::facade::identity::EntityId;
use worth_relational::facade::indexes::DerivedIndexId;
use worth_relational::facade::mvcc::RelationalTransactionIntent;
use worth_relational::facade::runtime::RelationalRuntime;
use worth_relational::facade::snapshots::SnapshotHandle;
use worth_relational::facade::transactions::{
    DeleteRelationIntent, MutationIntent, RelationMutationIntent, WorkerIntentBatch,
};
use worth_testkit_relational::aspect_storage::publications::release_test_commit_snapshot;
use worth_testkit_relational::durable_medium::TestDurableMedium;
use worth_testkit_relational::durable_publication::{
    capture, durable_runtime, memory_runtime, recover,
};
use worth_testkit_relational::shared_relational_certification_test_execution_policy::serial_request;

use super::super::durable_publication::branch_history_publications::fork;
use super::super::point_check::{current_snapshot, delete_relation, entities, relation};
use super::{closure_allows, install_closure};

pub(super) fn branch_snapshot(runtime: &RelationalRuntime, branch: &str) -> SnapshotHandle {
    let identity = runtime
        .branch_identity(&BranchId(branch.into()))
        .expect("the branch exists");
    let (_, basis) = runtime
        .observe_branch(&identity)
        .expect("observable branch");
    runtime
        .snapshots()
        .snapshot_for_observation(&basis.observation())
        .expect("branch snapshot")
}

pub(super) fn delete_on_branch(
    execution: &ExecutionRequest<'_, '_>,
    runtime: &RelationalRuntime,
    branch: &str,
    relation_id: worth_relational::facade::identity::RelationId,
) {
    let identity = runtime
        .branch_identity(&BranchId(branch.into()))
        .expect("the branch exists");
    let (_, basis) = runtime
        .observe_branch(&identity)
        .expect("observable branch");
    let mut transaction = runtime
        .begin_branch_transaction(&basis, RelationalTransactionIntent::ordinary())
        .expect("a branch transaction");
    transaction
        .push_batch(
            WorkerIntentBatch::new("branch-delete").push(MutationIntent::Relation(
                RelationMutationIntent::Delete(DeleteRelationIntent { relation_id }),
            )),
            execution.allocation_policy(),
        )
        .expect("the delete stages");
    let committed = transaction
        .commit(execution, runtime)
        .expect("the delete commits");
    release_test_commit_snapshot(runtime, &committed);
}

fn allows_at(
    execution: &ExecutionRequest<'_, '_>,
    runtime: &RelationalRuntime,
    snapshot: &SnapshotHandle,
    closure: DerivedIndexId,
    pair: (EntityId, EntityId),
) -> bool {
    closure_allows(execution, runtime, snapshot, pair, closure)
}

#[test]
fn an_as_of_snapshot_reads_the_closure_of_its_own_commit() {
    let host = serial_request();
    let execution = &ExecutionRequest::serial(&host);
    let runtime = memory_runtime();
    let closure = install_closure(&runtime, 64, 1 << 16);
    let [a, b, c] = entities(execution, &runtime, "as-of", 3)[..] else {
        unreachable!("three entities")
    };
    relation(execution, &runtime, "ab", a, b);
    let bc = relation(execution, &runtime, "bc", b, c);
    let before = current_snapshot(&runtime);
    delete_relation(execution, &runtime, bc);
    let after = current_snapshot(&runtime);
    assert!(allows_at(execution, &runtime, &before, closure, (a, c)));
    assert!(!allows_at(execution, &runtime, &after, closure, (a, c)));
    // The later commit never rewrites the earlier root's generation.
    assert!(allows_at(execution, &runtime, &before, closure, (a, c)));
    for snapshot in [before, after] {
        runtime
            .snapshots()
            .release_snapshot(&snapshot)
            .expect("release");
    }
}

#[test]
fn a_fork_keeps_one_closure_per_branch_as_each_side_is_edited() {
    let host = serial_request();
    let execution = &ExecutionRequest::serial(&host);
    let runtime = memory_runtime();
    let closure = install_closure(&runtime, 64, 1 << 16);
    let [a, b, c, d] = entities(execution, &runtime, "fork", 4)[..] else {
        unreachable!("four entities")
    };
    let ab = relation(execution, &runtime, "ab", a, b);
    relation(execution, &runtime, "bc", b, c);
    let cd = relation(execution, &runtime, "cd", c, d);
    fork(execution, &runtime, "edit-side");
    delete_relation(execution, &runtime, ab);
    delete_on_branch(execution, &runtime, "edit-side", cd);
    let main = current_snapshot(&runtime);
    let side = branch_snapshot(&runtime, "edit-side");
    assert!(
        !allows_at(execution, &runtime, &main, closure, (a, d)),
        "main cut a->b"
    );
    assert!(allows_at(execution, &runtime, &main, closure, (b, d)));
    assert!(
        !allows_at(execution, &runtime, &side, closure, (b, d)),
        "the side cut c->d"
    );
    assert!(allows_at(execution, &runtime, &side, closure, (a, c)));
    for snapshot in [main, side] {
        runtime
            .snapshots()
            .release_snapshot(&snapshot)
            .expect("release");
    }
}

#[test]
fn recovery_from_a_checkpoint_and_journal_tail_serves_the_same_closure() {
    let host = serial_request();
    let execution = &ExecutionRequest::serial(&host);
    let medium = TestDurableMedium::new();
    let producer = durable_runtime(&medium);
    let closure = install_closure(&producer, 64, 1 << 16);
    let nodes = entities(execution, &producer, "recovered", 5);
    for hop in 0..3 {
        relation(
            execution,
            &producer,
            &format!("before-{hop}"),
            nodes[hop],
            nodes[hop + 1],
        );
    }
    medium.file_checkpoint(capture(execution, &producer));
    // The tail after the checkpoint is replayed through ordinary maintenance.
    let tail = relation(execution, &producer, "tail", nodes[3], nodes[4]);
    relation(execution, &producer, "tail-cycle", nodes[4], nodes[1]);
    delete_relation(execution, &producer, tail);
    let pairs: Vec<(EntityId, EntityId)> = nodes
        .iter()
        .flat_map(|from| nodes.iter().map(move |to| (*from, *to)))
        .collect();
    let judged = |runtime: &RelationalRuntime| -> Vec<bool> {
        let snapshot = current_snapshot(runtime);
        let decisions = pairs
            .iter()
            .map(|pair| allows_at(execution, runtime, &snapshot, closure, *pair))
            .collect();
        runtime
            .snapshots()
            .release_snapshot(&snapshot)
            .expect("release");
        decisions
    };
    let produced = judged(&producer);
    let (recovered, _) = recover(execution, &medium);
    assert_eq!(judged(&recovered), produced);
    // A second recovery replays the same tail to the same closure.
    let (replayed, _) = recover(execution, &medium);
    assert_eq!(judged(&replayed), produced);
}
