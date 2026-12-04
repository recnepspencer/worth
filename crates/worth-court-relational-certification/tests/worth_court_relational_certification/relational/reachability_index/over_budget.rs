//! Capacity never refuses a commit. A closure whose graph exceeds its
//! declared depth or pairs goes over budget: it keeps its edges and no pairs,
//! names the limit, and its readers walk the relation live (counted as
//! fallbacks) with the same answers. A later commit that brings the graph
//! back under the declaration re-derives the closure and clears the mark.
//! The mark is part of the closure's value, so historical snapshots, forks
//! and recovery see the mark of their own commit.
use worth_execution::ExecutionRequest;
use worth_relational::facade::authorization::RelationalReachabilityIndexState;
use worth_relational::facade::identity::EntityId;
use worth_relational::facade::indexes::{DerivedIndexId, ReachabilityOverBudget};
use worth_relational::facade::runtime::RelationalRuntime;
use worth_relational::facade::snapshots::SnapshotHandle;
use worth_testkit_relational::durable_medium::TestDurableMedium;
use worth_testkit_relational::durable_publication::{
    capture, durable_runtime, memory_runtime, recover,
};
use worth_testkit_relational::shared_relational_certification_test_execution_policy::serial_request;

use super::super::durable_publication::branch_history_publications::fork;
use super::super::point_check::{current_snapshot, delete_relation, entities, relation};
use super::history::{branch_snapshot, delete_on_branch};
use super::maintenance::try_relate_all;
use super::{install_closure, judge, reach_path};

fn state(
    execution: &ExecutionRequest<'_, '_>,
    runtime: &RelationalRuntime,
    snapshot: &SnapshotHandle,
    closure: DerivedIndexId,
) -> RelationalReachabilityIndexState {
    runtime
        .reachability_index_states(snapshot, [closure], execution)
        .expect("the closure is installed")
        .pop()
        .expect("the closure has a generation")
}

/// The decision on `pair` at `snapshot`, after checking it against the live
/// walk; also whether the closure answered (`true`) or the step fell back.
fn decide(
    execution: &ExecutionRequest<'_, '_>,
    runtime: &RelationalRuntime,
    snapshot: &SnapshotHandle,
    pair: (EntityId, EntityId),
    closure: DerivedIndexId,
) -> (bool, bool) {
    let indexed = judge(
        execution,
        runtime,
        snapshot,
        pair,
        reach_path(64, Some(closure)),
    );
    let live = judge(execution, runtime, snapshot, pair, reach_path(64, None));
    assert_eq!(
        indexed.allowed, live.allowed,
        "closure and live walk disagree on {pair:?}"
    );
    let read =
        indexed.counters.reachability_ranges_read + indexed.counters.reachability_pairs_probed;
    let fell_back = indexed.counters.reachability_fallbacks;
    assert!(
        (read > 0) != (fell_back > 0),
        "a step either reads its closure or falls back: {:?}",
        indexed.counters
    );
    (indexed.allowed, read > 0)
}

fn at_head<T>(runtime: &RelationalRuntime, read: impl FnOnce(&SnapshotHandle) -> T) -> T {
    let snapshot = current_snapshot(runtime);
    let value = read(&snapshot);
    runtime
        .snapshots()
        .release_snapshot(&snapshot)
        .expect("release");
    value
}

/// `c0 -> c1 -> c2 -> c3 -> c4` with the shortcut `c0 -> c2`: within depth 3
/// only while the shortcut stands.
fn shortcut_chain(
    execution: &ExecutionRequest<'_, '_>,
    runtime: &RelationalRuntime,
) -> (
    Vec<EntityId>,
    worth_relational::facade::identity::RelationId,
) {
    let chain = entities(execution, runtime, "c", 5);
    for hop in 0..4 {
        relation(
            execution,
            runtime,
            &format!("link-{hop}"),
            chain[hop],
            chain[hop + 1],
        );
    }
    let shortcut = relation(execution, runtime, "shortcut", chain[0], chain[2]);
    (chain, shortcut)
}

#[test]
fn revoking_a_shortcut_past_the_cap_commits_and_falls_back_until_regranted() {
    let host = serial_request();
    let execution = &ExecutionRequest::serial(&host);
    let runtime = memory_runtime();
    let closure = install_closure(&runtime, 3, 1 << 16);
    let (chain, shortcut) = shortcut_chain(execution, &runtime);
    at_head(&runtime, |snapshot| {
        assert_eq!(
            state(execution, &runtime, snapshot, closure).over_budget,
            None
        );
        assert_eq!(
            decide(execution, &runtime, snapshot, (chain[0], chain[4]), closure),
            (true, true)
        );
    });
    // The revocation leaves c0 -> c4 four hops long: it commits anyway.
    delete_relation(execution, &runtime, shortcut);
    at_head(&runtime, |snapshot| {
        let over = state(execution, &runtime, snapshot, closure);
        assert_eq!(
            over.over_budget,
            Some(ReachabilityOverBudget::Depth { maximum_depth: 3 })
        );
        assert_eq!(over.pairs, 0);
        for (pair, allowed) in [
            ((chain[0], chain[4]), true),
            ((chain[4], chain[0]), false),
            ((chain[1], chain[3]), true),
        ] {
            assert_eq!(
                decide(execution, &runtime, snapshot, pair, closure),
                (allowed, false),
                "{pair:?} is answered by the live fallback"
            );
        }
    });
    // Regranting the shortcut brings the graph back: the closure answers.
    relation(execution, &runtime, "shortcut-again", chain[0], chain[2]);
    at_head(&runtime, |snapshot| {
        assert_eq!(
            state(execution, &runtime, snapshot, closure).over_budget,
            None
        );
        assert_eq!(
            decide(execution, &runtime, snapshot, (chain[0], chain[4]), closure),
            (true, true)
        );
    });
}

#[test]
fn a_closure_past_its_declared_pairs_falls_back_and_returns_when_cut() {
    let host = serial_request();
    let execution = &ExecutionRequest::serial(&host);
    let runtime = memory_runtime();
    let closure = install_closure(&runtime, 64, 6);
    let chain = entities(execution, &runtime, "pairs", 5);
    for hop in 0..3 {
        relation(
            execution,
            &runtime,
            &format!("link-{hop}"),
            chain[hop],
            chain[hop + 1],
        );
    }
    let extra = relation(execution, &runtime, "link-3", chain[3], chain[4]);
    at_head(&runtime, |snapshot| {
        assert_eq!(
            state(execution, &runtime, snapshot, closure).over_budget,
            Some(ReachabilityOverBudget::Pairs { maximum_pairs: 6 })
        );
        assert_eq!(
            decide(execution, &runtime, snapshot, (chain[0], chain[4]), closure),
            (true, false)
        );
    });
    delete_relation(execution, &runtime, extra);
    at_head(&runtime, |snapshot| {
        let back = state(execution, &runtime, snapshot, closure);
        assert_eq!((back.over_budget, back.pairs), (None, 6));
        assert_eq!(
            decide(execution, &runtime, snapshot, (chain[0], chain[4]), closure),
            (false, true)
        );
        assert_eq!(
            decide(execution, &runtime, snapshot, (chain[0], chain[3]), closure),
            (true, true)
        );
    });
}

/// Whether a commit fits depends on the graph it leaves: a chain one hop
/// past the depth, committed together with the shortcut that brings it back
/// (staged last), is exact; the same chain alone goes over budget.
#[test]
fn a_commit_fits_by_the_graph_it_leaves_not_its_edit_order() {
    let host = serial_request();
    let execution = &ExecutionRequest::serial(&host);
    for with_shortcut in [true, false] {
        let runtime = memory_runtime();
        let closure = install_closure(&runtime, 3, 1 << 16);
        let chain = entities(execution, &runtime, "batch", 5);
        let keys: Vec<String> = (0..4).map(|hop| format!("link-{hop}")).collect();
        let mut staged: Vec<(&str, (EntityId, EntityId))> = keys
            .iter()
            .enumerate()
            .map(|(hop, key)| (key.as_str(), (chain[hop], chain[hop + 1])))
            .collect();
        if with_shortcut {
            staged.push(("shortcut", (chain[0], chain[2])));
        }
        try_relate_all(execution, &runtime, &staged).expect("capacity never refuses");
        at_head(&runtime, |snapshot| {
            let expected =
                (!with_shortcut).then_some(ReachabilityOverBudget::Depth { maximum_depth: 3 });
            assert_eq!(
                state(execution, &runtime, snapshot, closure).over_budget,
                expected
            );
            assert_eq!(
                decide(execution, &runtime, snapshot, (chain[0], chain[4]), closure),
                (true, with_shortcut)
            );
        });
    }
}

/// The over-budget mark is versioned with its commit: an As-Of snapshot
/// keeps its own state, a fork diverges per branch, and recovery from a
/// checkpoint plus its journal tail serves the producer's state.
#[test]
fn the_over_budget_mark_survives_as_of_snapshots_forks_and_recovery() {
    let host = serial_request();
    let execution = &ExecutionRequest::serial(&host);
    let runtime = memory_runtime();
    let closure = install_closure(&runtime, 3, 1 << 16);
    let (chain, shortcut) = shortcut_chain(execution, &runtime);
    let exact = current_snapshot(&runtime);
    fork(execution, &runtime, "side");
    delete_relation(execution, &runtime, shortcut);
    let over = current_snapshot(&runtime);
    let side = branch_snapshot(&runtime, "side");
    assert_eq!(
        state(execution, &runtime, &exact, closure).over_budget,
        None
    );
    assert!(state(execution, &runtime, &over, closure)
        .over_budget
        .is_some());
    assert_eq!(
        state(execution, &runtime, &side, closure).over_budget,
        None,
        "the fork kept the shortcut"
    );
    assert_eq!(
        decide(execution, &runtime, &exact, (chain[0], chain[4]), closure),
        (true, true)
    );
    assert_eq!(
        decide(execution, &runtime, &over, (chain[0], chain[4]), closure),
        (true, false)
    );
    assert_eq!(
        decide(execution, &runtime, &side, (chain[0], chain[4]), closure),
        (true, true)
    );
    for snapshot in [exact, over, side] {
        runtime
            .snapshots()
            .release_snapshot(&snapshot)
            .expect("release");
    }
    // The side branch then goes over budget on its own.
    delete_on_branch(execution, &runtime, "side", shortcut);
    let side = branch_snapshot(&runtime, "side");
    assert!(state(execution, &runtime, &side, closure)
        .over_budget
        .is_some());
    runtime
        .snapshots()
        .release_snapshot(&side)
        .expect("release");

    // Recovery: over budget at the checkpoint, back to exact in the tail.
    let medium = TestDurableMedium::new();
    let producer = durable_runtime(&medium);
    let recovered_closure = install_closure(&producer, 3, 1 << 16);
    let (chain, shortcut) = shortcut_chain(execution, &producer);
    delete_relation(execution, &producer, shortcut);
    medium.file_checkpoint(capture(execution, &producer));
    let produced_over = at_head(&producer, |snapshot| {
        state(execution, &producer, snapshot, recovered_closure)
    });
    assert!(produced_over.over_budget.is_some());
    let (recovered, _) = recover(execution, &medium);
    let recovered_over = at_head(&recovered, |snapshot| {
        state(execution, &recovered, snapshot, recovered_closure)
    });
    assert_eq!(recovered_over, produced_over);
    relation(execution, &producer, "regrant", chain[0], chain[2]);
    let produced = at_head(&producer, |snapshot| {
        state(execution, &producer, snapshot, recovered_closure)
    });
    assert_eq!(produced.over_budget, None);
    let (replayed, _) = recover(execution, &medium);
    let replayed_state = at_head(&replayed, |snapshot| {
        state(execution, &replayed, snapshot, recovered_closure)
    });
    assert_eq!(
        replayed_state, produced,
        "the tail's regrant re-derives the closure on replay"
    );
    at_head(&replayed, |snapshot| {
        assert_eq!(
            decide(
                execution,
                &replayed,
                snapshot,
                (chain[0], chain[4]),
                recovered_closure
            ),
            (true, true)
        );
    });
}
