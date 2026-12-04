//! A closure-answered decision depends on the closure entries it read, not on
//! the relations behind them. An edge write that changes reachability
//! changes those entries in the same commit, so both currentness routes (the
//! re-evaluating comparison and the durable stamp) notice it; a write that
//! leaves the read entries alone keeps the decision current.
use worth_execution::ExecutionRequest;
use worth_relational::facade::authorization::{
    RelationalAuthorizationDurableDependencies, RelationalAuthorizationObservationEvidence,
    RelationalAuthorizationObservationFreshness as Freshness,
    RelationalAuthorizationObservationPlan,
};
use worth_relational::facade::identity::EntityId;
use worth_relational::facade::indexes::DerivedIndexId;
use worth_relational::facade::runtime::RelationalRuntime;
use worth_testkit_relational::durable_publication::memory_runtime;
use worth_testkit_relational::shared_relational_certification_test_execution_policy::serial_request;

use super::super::point_check::{
    current_snapshot, delete_relation, entities, relation, ENTITY_KIND,
};
use super::{install_closure, reach_path};

struct Observed {
    evidence: RelationalAuthorizationObservationEvidence,
    stamp: RelationalAuthorizationDurableDependencies,
}

fn observe(
    execution: &ExecutionRequest<'_, '_>,
    runtime: &RelationalRuntime,
    closure: DerivedIndexId,
    (principal, scope): (EntityId, EntityId),
) -> Observed {
    let plan = RelationalAuthorizationObservationPlan::try_new(
        current_snapshot(runtime),
        principal,
        scope,
        ENTITY_KIND,
        ENTITY_KIND,
        [reach_path(64, Some(closure))],
    )
    .expect("a valid reach path");
    let evidence = runtime
        .observe_authorization(plan, execution)
        .expect("observable");
    assert!(
        evidence.paths()[0].adjacency_lists().is_empty(),
        "a closure-answered decision keeps no relation dependency"
    );
    assert!(!evidence.paths()[0].reachability_reads().is_empty());
    let stamp = runtime
        .capture_authorization_durable_dependencies(&evidence, execution)
        .expect("closure reads fit the stamp");
    Observed { evidence, stamp }
}

/// Both currentness routes at the current head: (comparison, stamp matches).
fn currentness(
    execution: &ExecutionRequest<'_, '_>,
    runtime: &RelationalRuntime,
    observed: &Observed,
) -> (Freshness, bool) {
    let snapshot = current_snapshot(runtime);
    let compared =
        runtime.compare_authorization_observation(&observed.evidence, snapshot.clone(), execution);
    let matched = observed
        .stamp
        .source_revisions_match(runtime, execution, &snapshot)
        == Ok(true);
    (compared, matched)
}

#[test]
fn cutting_the_witness_path_stales_a_closure_answered_allow() {
    let host = serial_request();
    let execution = &ExecutionRequest::serial(&host);
    let runtime = memory_runtime();
    let closure = install_closure(&runtime, 64, 1 << 16);
    let [a, b, c] = entities(execution, &runtime, "allow", 3)[..] else {
        unreachable!("three entities")
    };
    relation(execution, &runtime, "ab", a, b);
    let bc = relation(execution, &runtime, "bc", b, c);
    let observed = observe(execution, &runtime, closure, (a, c));
    assert!(observed.evidence.paths()[0].matched());
    delete_relation(execution, &runtime, bc);
    assert_eq!(
        currentness(execution, &runtime, &observed),
        (Freshness::Stale, false)
    );
}

#[test]
fn a_new_path_stales_a_closure_answered_deny() {
    let host = serial_request();
    let execution = &ExecutionRequest::serial(&host);
    let runtime = memory_runtime();
    let closure = install_closure(&runtime, 64, 1 << 16);
    let [a, b, c] = entities(execution, &runtime, "deny", 3)[..] else {
        unreachable!("three entities")
    };
    relation(execution, &runtime, "ab", a, b);
    let observed = observe(execution, &runtime, closure, (a, c));
    assert!(!observed.evidence.paths()[0].matched());
    relation(execution, &runtime, "bc", b, c);
    assert_eq!(
        currentness(execution, &runtime, &observed),
        (Freshness::Stale, false)
    );
}

#[test]
fn an_edge_elsewhere_keeps_a_closure_answered_decision_current() {
    let host = serial_request();
    let execution = &ExecutionRequest::serial(&host);
    let runtime = memory_runtime();
    let closure = install_closure(&runtime, 64, 1 << 16);
    let [a, b, c, x, y] = entities(execution, &runtime, "elsewhere", 5)[..] else {
        unreachable!("five entities")
    };
    relation(execution, &runtime, "ab", a, b);
    relation(execution, &runtime, "bc", b, c);
    let observed = observe(execution, &runtime, closure, (a, c));
    relation(execution, &runtime, "xy", x, y);
    assert_eq!(
        currentness(execution, &runtime, &observed),
        (Freshness::Fresh, true)
    );
}
