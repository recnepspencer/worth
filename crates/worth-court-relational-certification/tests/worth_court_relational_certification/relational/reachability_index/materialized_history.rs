//! A materialized path versioned with every root: an As-Of snapshot and a
//! fork read the materialization of their own commit, recovery from a
//! checkpoint plus its journal tail serves the producer's materialization,
//! and a materialized decision goes stale exactly when its entries move.
use worth_execution::ExecutionRequest;
use worth_relational::facade::authorization::RelationalAuthorizationObservationPlan;
use worth_relational::facade::identity::EntityId;
use worth_relational::facade::runtime::RelationalRuntime;
use worth_testkit_relational::durable_medium::TestDurableMedium;
use worth_testkit_relational::durable_publication::{
    capture, durable_runtime, memory_runtime, recover,
};
use worth_testkit_relational::shared_relational_certification_test_execution_policy::serial_request;

use super::super::durable_publication::branch_history_publications::fork;
use super::super::point_check::{
    current_snapshot, delete_relation, entities, relation, ENTITY_KIND,
};
use super::history::{branch_snapshot, delete_on_branch};
use super::materialized::{allows, allows_at, install, path};

#[test]
fn as_of_snapshots_and_forks_keep_the_materialization_of_their_commit() {
    let host = serial_request();
    let execution = &ExecutionRequest::serial(&host);
    let runtime = memory_runtime();
    let indexes = install(&runtime, 1 << 16);
    let [p, x, a, y, s] = entities(execution, &runtime, "h", 5)[..] else {
        unreachable!("five entities")
    };
    relation(execution, &runtime, "px", p, x);
    let xa = relation(execution, &runtime, "xa", x, a);
    relation(execution, &runtime, "ay", a, y);
    let ys = relation(execution, &runtime, "ys", y, s);
    let before = current_snapshot(&runtime);
    fork(execution, &runtime, "side");
    delete_relation(execution, &runtime, xa);
    delete_on_branch(execution, &runtime, "side", ys);
    let main = current_snapshot(&runtime);
    let side = branch_snapshot(&runtime, "side");
    assert!(
        allows_at(execution, &runtime, &before, (p, s), indexes),
        "As-Of before the deletes"
    );
    assert!(
        !allows_at(execution, &runtime, &main, (p, s), indexes),
        "main cut x -> a"
    );
    assert!(
        !allows_at(execution, &runtime, &side, (p, s), indexes),
        "side cut y -> s"
    );
    assert!(
        allows_at(execution, &runtime, &side, (p, y), indexes),
        "side keeps x -> a"
    );
    assert!(!allows_at(execution, &runtime, &main, (p, y), indexes));
    for snapshot in [before, main, side] {
        runtime
            .snapshots()
            .release_snapshot(&snapshot)
            .expect("release");
    }
}

#[test]
fn recovery_from_a_checkpoint_and_journal_tail_serves_the_same_materialization() {
    let host = serial_request();
    let execution = &ExecutionRequest::serial(&host);
    let medium = TestDurableMedium::new();
    let producer = durable_runtime(&medium);
    let indexes = install(&producer, 1 << 16);
    let nodes = entities(execution, &producer, "r", 5);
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
    // The tail is replayed through ordinary maintenance: a link, a cycle and
    // a delete.
    let tail = relation(execution, &producer, "tail", nodes[3], nodes[4]);
    relation(execution, &producer, "tail-cycle", nodes[4], nodes[1]);
    delete_relation(execution, &producer, tail);
    let pairs: Vec<(EntityId, EntityId)> = nodes
        .iter()
        .flat_map(|from| nodes.iter().map(move |to| (*from, *to)))
        .collect();
    let judged = |runtime: &RelationalRuntime| -> Vec<bool> {
        pairs
            .iter()
            .map(|pair| allows(execution, runtime, *pair, indexes))
            .collect()
    };
    let produced = judged(&producer);
    assert!(produced.iter().any(|allowed| *allowed));
    let (recovered, _) = recover(execution, &medium);
    assert_eq!(judged(&recovered), produced);
    let (replayed, _) = recover(execution, &medium);
    assert_eq!(judged(&replayed), produced);
}

/// A materialized decision depends on the materialization entries it read:
/// cutting its only path stales an allow, a new path stales a deny (both
/// currentness routes), and an edge outside the read entries keeps the
/// decision current.
#[test]
fn materialized_decisions_go_stale_exactly_when_their_entries_move() {
    use worth_relational::facade::authorization::RelationalAuthorizationObservationFreshness as Freshness;
    let host = serial_request();
    let execution = &ExecutionRequest::serial(&host);
    let runtime = memory_runtime();
    let indexes = install(&runtime, 1 << 16);
    let [p, x, y, s, q, far, other] = entities(execution, &runtime, "f", 7)[..] else {
        unreachable!("seven entities")
    };
    relation(execution, &runtime, "px", p, x);
    let xy = relation(execution, &runtime, "xy", x, y);
    relation(execution, &runtime, "ys", y, s);
    let observe = |pair: (EntityId, EntityId)| {
        let plan = RelationalAuthorizationObservationPlan::try_new(
            current_snapshot(&runtime),
            pair.0,
            pair.1,
            ENTITY_KIND,
            ENTITY_KIND,
            [path(Some(indexes))],
        )
        .expect("a valid path");
        let evidence = runtime
            .observe_authorization(plan, execution)
            .expect("observable");
        let stamp = runtime
            .capture_authorization_durable_dependencies(&evidence, execution)
            .expect("materialization reads fit the stamp");
        (evidence, stamp)
    };
    let currentness = |observed: &(
        _,
        worth_relational::facade::authorization::RelationalAuthorizationDurableDependencies,
    )| {
        let snapshot = current_snapshot(&runtime);
        let compared =
            runtime.compare_authorization_observation(&observed.0, snapshot.clone(), execution);
        let matched = observed
            .1
            .source_revisions_match(&runtime, execution, &snapshot)
            == Ok(true);
        (compared, matched)
    };
    let allow = observe((p, s));
    let deny = observe((q, s));
    assert!(allow.0.paths()[0].matched() && !deny.0.paths()[0].matched());
    // An edge no read entry covers.
    relation(execution, &runtime, "far", far, other);
    assert_eq!(currentness(&allow), (Freshness::Fresh, true));
    assert_eq!(currentness(&deny), (Freshness::Fresh, true));
    // A new path for q stales the deny.
    relation(execution, &runtime, "qx", q, x);
    assert_eq!(currentness(&deny), (Freshness::Stale, false));
    // Cutting x -> y stales the allow.
    delete_relation(execution, &runtime, xy);
    assert_eq!(currentness(&allow), (Freshness::Stale, false));
}
