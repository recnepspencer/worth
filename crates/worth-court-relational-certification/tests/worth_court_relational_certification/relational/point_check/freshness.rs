//! A point check's retained read set notices every write that creates or
//! breaks a witness, for allow and for deny, including when the check met in
//! the middle of its path.
//!
//! Each case observes, writes, then checks both currentness routes: the
//! re-evaluating comparison must turn stale, and the retained dependency
//! stamp must stop matching the new snapshot.
use worth_execution::ExecutionRequest;
use worth_relational::facade::authorization::{
    RelationalAuthorizationDurableDependencies, RelationalAuthorizationObservationEvidence,
    RelationalAuthorizationObservationFreshness, RelationalAuthorizationObservationPlan,
    RelationalAuthorizationPathPlan,
};
use worth_relational::facade::identity::{EntityId, RelationId};
use worth_relational::facade::runtime::RelationalRuntime;
use worth_testkit_relational::aspect_storage::publications::release_test_commit_snapshot;
use worth_testkit_relational::cold_recovery::update_entity;
use worth_testkit_relational::durable_publication::memory_runtime;
use worth_testkit_relational::shared_relational_certification_test_execution_policy::serial_request;

use super::{
    crowd, current_snapshot, delete_relation, entity, forward, forward_path, named, relation,
    relations, ENTITY_KIND,
};

fn delete_entity(execution: &ExecutionRequest<'_, '_>, runtime: &RelationalRuntime, id: EntityId) {
    let commit = worth_testkit_relational::ordinary_records::delete_entity(execution, runtime, id);
    release_test_commit_snapshot(runtime, &commit);
}

/// `principal -> member -> scope`, where the member must be named `member`.
fn guarded_path() -> RelationalAuthorizationPathPlan {
    RelationalAuthorizationPathPlan::new([forward(), forward()], [named(1, "member")])
}

struct Observed {
    evidence: RelationalAuthorizationObservationEvidence,
    stamp: RelationalAuthorizationDurableDependencies,
}

fn observe(
    execution: &ExecutionRequest<'_, '_>,
    runtime: &RelationalRuntime,
    principal: EntityId,
    scope: EntityId,
) -> Observed {
    let snapshot = current_snapshot(&runtime);
    let plan = RelationalAuthorizationObservationPlan::try_new(
        snapshot,
        principal,
        scope,
        ENTITY_KIND,
        ENTITY_KIND,
        [guarded_path()],
    )
    .expect("valid path");
    let evidence = runtime
        .observe_authorization(plan, execution)
        .expect("observable");
    let stamp = runtime
        .capture_authorization_durable_dependencies(&evidence, execution)
        .expect("retained dependencies fit the stamp");
    Observed { evidence, stamp }
}

/// After a write that changed the decision, both currentness routes refuse.
fn assert_noticed(
    execution: &ExecutionRequest<'_, '_>,
    runtime: &RelationalRuntime,
    observed: &Observed,
) {
    let snapshot = current_snapshot(&runtime);
    assert_eq!(
        runtime.compare_authorization_observation(&observed.evidence, snapshot.clone(), execution),
        RelationalAuthorizationObservationFreshness::Stale
    );
    // A depended record that no longer exists refuses the stamp outright.
    assert!(!matches!(
        observed
            .stamp
            .source_revisions_match(runtime, execution, &snapshot),
        Ok(true)
    ));
}

struct Chain {
    runtime: RelationalRuntime,
    principal: EntityId,
    member: EntityId,
    scope: EntityId,
    to_scope: RelationId,
}

fn chain(execution: &ExecutionRequest<'_, '_>) -> Chain {
    let runtime = memory_runtime();
    let principal = entity(execution, &runtime, "principal");
    let member = entity(execution, &runtime, "member");
    let scope = entity(execution, &runtime, "scope");
    relation(execution, &runtime, "to-member", principal, member);
    let to_scope = relation(execution, &runtime, "to-scope", member, scope);
    Chain {
        runtime,
        principal,
        member,
        scope,
        to_scope,
    }
}

#[test]
fn removing_the_witness_edge_stales_an_allow() {
    let host_request = serial_request();
    let execution = &worth_execution::ExecutionRequest::serial(&host_request);
    let world = chain(execution);
    let observed = observe(execution, &world.runtime, world.principal, world.scope);
    assert!(observed.evidence.paths()[0].matched());

    delete_relation(execution, &world.runtime, world.to_scope);
    assert_noticed(execution, &world.runtime, &observed);
}

#[test]
fn a_witness_entity_losing_its_when_field_stales_an_allow() {
    let host_request = serial_request();
    let execution = &worth_execution::ExecutionRequest::serial(&host_request);
    let world = chain(execution);
    let observed = observe(execution, &world.runtime, world.principal, world.scope);
    assert!(observed.evidence.paths()[0].matched());

    update_entity(execution, &world.runtime, world.member, "suspended");
    assert_noticed(execution, &world.runtime, &observed);
}

#[test]
fn a_witness_entity_ceasing_to_live_stales_an_allow() {
    let host_request = serial_request();
    let execution = &worth_execution::ExecutionRequest::serial(&host_request);
    let world = chain(execution);
    let observed = observe(execution, &world.runtime, world.principal, world.scope);
    assert!(observed.evidence.paths()[0].matched());

    delete_entity(execution, &world.runtime, world.member);
    assert_noticed(execution, &world.runtime, &observed);
}

#[test]
fn a_new_edge_into_the_scope_stales_a_deny() {
    let host_request = serial_request();
    let execution = &worth_execution::ExecutionRequest::serial(&host_request);
    let runtime = memory_runtime();
    let principal = entity(execution, &runtime, "principal");
    let member = entity(execution, &runtime, "member");
    let scope = entity(execution, &runtime, "scope");
    relation(execution, &runtime, "to-member", principal, member);
    let observed = observe(execution, &runtime, principal, scope);
    assert!(!observed.evidence.paths()[0].matched());

    relation(execution, &runtime, "granted", member, scope);
    assert_noticed(execution, &runtime, &observed);
}

#[test]
fn a_member_regaining_its_when_field_stales_a_deny() {
    let host_request = serial_request();
    let execution = &worth_execution::ExecutionRequest::serial(&host_request);
    let world = chain(execution);
    update_entity(execution, &world.runtime, world.member, "suspended");
    let observed = observe(execution, &world.runtime, world.principal, world.scope);
    assert!(!observed.evidence.paths()[0].matched());

    update_entity(execution, &world.runtime, world.member, "member");
    assert_noticed(execution, &world.runtime, &observed);
}

/// The scope's group has more members than one budgeted backward read
/// allows, so the check meets in the middle: the principal's own forward
/// list decides the deny, and an edge added there must be noticed.
#[test]
fn a_new_principal_edge_stales_a_deny_that_met_in_the_middle() {
    let host_request = serial_request();
    let execution = &worth_execution::ExecutionRequest::serial(&host_request);
    let runtime = memory_runtime();
    let principal = entity(execution, &runtime, "principal");
    let scope = entity(execution, &runtime, "scope");
    let member = entity(execution, &runtime, "member");
    let elsewhere = entity(execution, &runtime, "elsewhere");
    let crowd = crowd(execution, &runtime, "crowd", 300);
    let mut edges = vec![(member, scope), (principal, elsewhere)];
    edges.extend(crowd.iter().map(|other| (*other, member)));
    relations(execution, &runtime, "crowd-member", &edges);
    let observed = observe(execution, &runtime, principal, scope);
    assert!(!observed.evidence.paths()[0].matched());
    assert!(observed.evidence.counters().adjacency_edges_inspected < 300);

    relation(execution, &runtime, "joined", principal, member);
    assert_noticed(execution, &runtime, &observed);
}

/// `principal -> a -> b -> scope`, where `b` has more predecessors than one
/// budgeted backward read allows. The check meets after its first forward
/// step, and the new edge `principal -> a` touches no list read backward:
/// only the principal's own forward list can notice it.
#[test]
fn a_new_edge_on_a_forward_step_stales_a_deny_that_met_in_the_middle() {
    let host_request = serial_request();
    let execution = &worth_execution::ExecutionRequest::serial(&host_request);
    let runtime = memory_runtime();
    let principal = entity(execution, &runtime, "principal");
    let scope = entity(execution, &runtime, "scope");
    let a = entity(execution, &runtime, "a");
    let b = entity(execution, &runtime, "b");
    let elsewhere = entity(execution, &runtime, "elsewhere");
    let crowd = crowd(execution, &runtime, "crowd", 300);
    let mut edges = vec![(b, scope), (a, b), (principal, elsewhere)];
    edges.extend(crowd.iter().map(|other| (*other, b)));
    relations(execution, &runtime, "crowd-b", &edges);
    let path = forward_path(3);
    let snapshot = current_snapshot(&runtime);
    let plan = RelationalAuthorizationObservationPlan::try_new(
        snapshot,
        principal,
        scope,
        ENTITY_KIND,
        ENTITY_KIND,
        [path],
    )
    .expect("valid path");
    let evidence = runtime
        .observe_authorization(plan, execution)
        .expect("observable");
    let stamp = runtime
        .capture_authorization_durable_dependencies(&evidence, execution)
        .expect("retained dependencies fit the stamp");
    let observed = Observed { evidence, stamp };
    assert!(!observed.evidence.paths()[0].matched());

    relation(execution, &runtime, "joined", principal, a);
    assert_noticed(execution, &runtime, &observed);
}

#[test]
fn an_unrelated_write_keeps_a_point_check_current() {
    let host_request = serial_request();
    let execution = &worth_execution::ExecutionRequest::serial(&host_request);
    let world = chain(execution);
    let observed = observe(execution, &world.runtime, world.principal, world.scope);
    let left = entity(execution, &world.runtime, "left");
    let right = entity(execution, &world.runtime, "right");
    relation(execution, &world.runtime, "unrelated", left, right);
    let snapshot = current_snapshot(&world.runtime);
    assert_eq!(
        world.runtime.compare_authorization_observation(
            &observed.evidence,
            snapshot.clone(),
            execution
        ),
        RelationalAuthorizationObservationFreshness::Fresh
    );
    assert!(observed
        .stamp
        .source_revisions_match(&world.runtime, execution, &snapshot)
        .expect("stamp is checkable"));
}
