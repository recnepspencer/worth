//! The closure follows every edge write in the write's own commit: deletion
//! keeps reachability an alternative path still supports, drops what only
//! the cut edge (or a cycle through it) supported, and a commit that would
//! exceed the declaration is refused with the closure left as it was.
use worth_execution::ExecutionRequest;
use worth_foundational::facade::PortableRecordAspectPatch;
use worth_relational::facade::identity::{EntityId, PartitionId};
use worth_relational::facade::indexes::{
    DerivedIndexMaintenanceDenialKind, ReachabilityCapacityLimit,
};
use worth_relational::facade::runtime::RelationalRuntime;
use worth_relational::facade::symbols::ClientKey;
use worth_relational::facade::transactions::{
    CreateIntent, EntityReference, MutationIntent, RelationAspectCreateIntent,
    TransactionCommitError, WorkerIntentBatch,
};
use worth_testkit_relational::aspect_storage::publications::{
    begin_main_transaction, release_test_commit_snapshot,
};
use worth_testkit_relational::durable_publication::memory_runtime;
use worth_testkit_relational::shared_relational_certification_test_execution_policy::serial_request;

use super::super::point_check::{
    current_snapshot, delete_relation, entities, relation, RELATION_KIND,
};
use super::{closure_allows, install_closure};

fn allows(
    execution: &ExecutionRequest<'_, '_>,
    runtime: &RelationalRuntime,
    closure: worth_relational::facade::indexes::DerivedIndexId,
    pair: (EntityId, EntityId),
) -> bool {
    let snapshot = current_snapshot(runtime);
    let allowed = closure_allows(execution, runtime, &snapshot, pair, closure);
    runtime
        .snapshots()
        .release_snapshot(&snapshot)
        .expect("release");
    allowed
}

#[test]
fn deleting_one_side_of_a_diamond_keeps_the_other_side_reaching() {
    let host = serial_request();
    let execution = &ExecutionRequest::serial(&host);
    let runtime = memory_runtime();
    let closure = install_closure(&runtime, 64, 1 << 16);
    let [a, b, c, d] = entities(execution, &runtime, "diamond", 4)[..] else {
        unreachable!("four entities")
    };
    let ab = relation(execution, &runtime, "ab", a, b);
    let ac = relation(execution, &runtime, "ac", a, c);
    relation(execution, &runtime, "bd", b, d);
    relation(execution, &runtime, "cd", c, d);
    assert!(allows(execution, &runtime, closure, (a, d)));
    delete_relation(execution, &runtime, ab);
    assert!(
        allows(execution, &runtime, closure, (a, d)),
        "a reaches d through c"
    );
    assert!(!allows(execution, &runtime, closure, (a, b)));
    delete_relation(execution, &runtime, ac);
    assert!(
        !allows(execution, &runtime, closure, (a, d)),
        "no path remains"
    );
}

#[test]
fn cutting_a_cycle_drops_the_pairs_only_the_cycle_supported() {
    let host = serial_request();
    let execution = &ExecutionRequest::serial(&host);
    let runtime = memory_runtime();
    let closure = install_closure(&runtime, 64, 1 << 16);
    let [a, b, c, d] = entities(execution, &runtime, "cycle", 4)[..] else {
        unreachable!("four entities")
    };
    relation(execution, &runtime, "ab", a, b);
    relation(execution, &runtime, "bc", b, c);
    let ca = relation(execution, &runtime, "ca", c, a);
    relation(execution, &runtime, "cd", c, d);
    assert!(
        allows(execution, &runtime, closure, (a, a)),
        "a lies on a cycle"
    );
    assert!(allows(execution, &runtime, closure, (b, a)));
    delete_relation(execution, &runtime, ca);
    assert!(
        !allows(execution, &runtime, closure, (a, a)),
        "a cycle never supports itself"
    );
    assert!(!allows(execution, &runtime, closure, (b, a)));
    assert!(
        allows(execution, &runtime, closure, (a, d)),
        "the forward path survives"
    );
}

#[test]
fn deleting_an_entity_removes_every_path_through_it() {
    let host = serial_request();
    let execution = &ExecutionRequest::serial(&host);
    let runtime = memory_runtime();
    let closure = install_closure(&runtime, 64, 1 << 16);
    let [a, b, c] = entities(execution, &runtime, "through", 3)[..] else {
        unreachable!("three entities")
    };
    relation(execution, &runtime, "ab", a, b);
    relation(execution, &runtime, "bc", b, c);
    assert!(allows(execution, &runtime, closure, (a, c)));
    let deleted = worth_testkit_relational::ordinary_records::delete_entity(execution, &runtime, b);
    release_test_commit_snapshot(&runtime, &deleted);
    assert!(!allows(execution, &runtime, closure, (a, c)));
}

/// Stage one relation and return the commit's outcome without unwrapping it.
fn try_relate(
    execution: &ExecutionRequest<'_, '_>,
    runtime: &RelationalRuntime,
    key: &str,
    pair: (EntityId, EntityId),
) -> Result<(), TransactionCommitError> {
    try_relate_all(execution, runtime, &[(key, pair)])
}

/// Stage every relation in one commit, in order (later relations get later
/// ids), and return the commit's outcome.
fn try_relate_all(
    execution: &ExecutionRequest<'_, '_>,
    runtime: &RelationalRuntime,
    relations: &[(&str, (EntityId, EntityId))],
) -> Result<(), TransactionCommitError> {
    let mut transaction = begin_main_transaction(runtime);
    for (key, (source, target)) in relations {
        let batch = WorkerIntentBatch::new(*key).push(MutationIntent::Create(
            CreateIntent::RelationAspects(RelationAspectCreateIntent {
                partition_id: PartitionId::main(),
                kind_id: RELATION_KIND,
                client_key: ClientKey::raw(*key),
                source: EntityReference::Existing(*source),
                target: EntityReference::Existing(*target),
                aspect_patch: PortableRecordAspectPatch::new([]),
            }),
        ));
        transaction
            .push_batch(batch, execution.allocation_policy())
            .expect("the relation stages");
    }
    let committed = transaction.commit(execution, runtime)?;
    release_test_commit_snapshot(runtime, &committed);
    Ok(())
}

fn capacity_refusal(refused: Result<(), TransactionCommitError>) -> ReachabilityCapacityLimit {
    match refused {
        Err(TransactionCommitError::Publication { error, .. }) => {
            match error.index_maintenance_denial().map(|denial| &denial.kind) {
                Some(DerivedIndexMaintenanceDenialKind::ReachabilityCapacityExceeded {
                    limit,
                    ..
                }) => *limit,
                other => panic!("expected a closure capacity refusal, got {other:?}"),
            }
        }
        other => panic!("expected a publication refusal, got {other:?}"),
    }
}

/// A chain exactly as long as the declared depth commits; one more link is
/// refused, and the refused commit leaves the closure and the graph as they
/// were.
#[test]
fn a_chain_at_the_declared_depth_commits_and_one_link_more_is_refused() {
    let host = serial_request();
    let execution = &ExecutionRequest::serial(&host);
    let runtime = memory_runtime();
    let closure = install_closure(&runtime, 4, 1 << 16);
    let chain = entities(execution, &runtime, "chain", 6);
    for hop in 0..4 {
        try_relate(
            execution,
            &runtime,
            &format!("link-{hop}"),
            (chain[hop], chain[hop + 1]),
        )
        .expect("a chain within the declared depth commits");
    }
    assert!(allows(execution, &runtime, closure, (chain[0], chain[4])));
    let refused = try_relate(execution, &runtime, "link-4", (chain[4], chain[5]));
    assert_eq!(
        capacity_refusal(refused),
        ReachabilityCapacityLimit::Depth { maximum: 4 }
    );
    assert!(!allows(execution, &runtime, closure, (chain[4], chain[5])));
    assert!(!allows(execution, &runtime, closure, (chain[0], chain[5])));
    assert!(allows(execution, &runtime, closure, (chain[0], chain[4])));
    // The refused commit left nothing behind: the next valid edit applies to
    // the closure the last published commit kept.
    try_relate(execution, &runtime, "shortcut", (chain[0], chain[3]))
        .expect("a shortcut within the depth commits");
    assert!(allows(execution, &runtime, closure, (chain[0], chain[4])));
}

/// A four-node chain holds six pairs; a fifth node would add four more.
#[test]
fn a_closure_past_its_declared_pairs_is_refused() {
    let host = serial_request();
    let execution = &ExecutionRequest::serial(&host);
    let runtime = memory_runtime();
    let closure = install_closure(&runtime, 64, 6);
    let chain = entities(execution, &runtime, "pairs", 5);
    for hop in 0..3 {
        try_relate(
            execution,
            &runtime,
            &format!("link-{hop}"),
            (chain[hop], chain[hop + 1]),
        )
        .expect("six pairs fit");
    }
    let refused = try_relate(execution, &runtime, "link-3", (chain[3], chain[4]));
    assert_eq!(
        capacity_refusal(refused),
        ReachabilityCapacityLimit::Pairs { maximum: 6 }
    );
    assert!(allows(execution, &runtime, closure, (chain[0], chain[3])));
    assert!(!allows(execution, &runtime, closure, (chain[0], chain[4])));
}

/// The declared depth is judged on the graph a commit leaves: a chain one
/// hop past the depth, committed together with the shortcut that brings it
/// back within it (staged last), commits; the same chain alone is refused.
#[test]
fn a_commit_fits_its_declared_depth_by_the_graph_it_leaves_not_its_edit_order() {
    let host = serial_request();
    let execution = &ExecutionRequest::serial(&host);
    let runtime = memory_runtime();
    let closure = install_closure(&runtime, 3, 1 << 16);
    let chain = entities(execution, &runtime, "batch", 5);
    let links: Vec<(String, (EntityId, EntityId))> = (0..4)
        .map(|hop| (format!("link-{hop}"), (chain[hop], chain[hop + 1])))
        .collect();
    let mut staged: Vec<(&str, (EntityId, EntityId))> = links
        .iter()
        .map(|(key, pair)| (key.as_str(), *pair))
        .collect();
    assert_eq!(
        capacity_refusal(try_relate_all(execution, &runtime, &staged)),
        ReachabilityCapacityLimit::Depth { maximum: 3 }
    );
    staged.push(("shortcut", (chain[0], chain[2])));
    try_relate_all(execution, &runtime, &staged)
        .expect("the chain with its shortcut fits the declared depth");
    assert!(allows(execution, &runtime, closure, (chain[0], chain[4])));
    assert!(allows(execution, &runtime, closure, (chain[1], chain[4])));
}
