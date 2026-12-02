//! Court tests for bounded transitive traversal, cycle-safe fixed-point
//! stabilization, non-vacuous `throughAll`, single-pass subject reachability,
//! and outsider short-circuiting over the public `RelationalRuntime` facade.
use std::collections::BTreeSet;

use worth_execution::ExecutionRequest;
use worth_foundational::facade::PortableRecordAspectPatch;
use worth_relational::facade::authorization::{
    RelationalAuthorizationEvaluationMode, RelationalAuthorizationObservationPlan,
    RelationalAuthorizationPathPlan, RelationalAuthorizationPlanDenial,
    RelationalAuthorizationSubjectReach, RelationalAuthorizationSubjectReachPlan,
    RelationalAuthorizationTraversal, RelationalAuthorizationTraversalDirection as Direction,
    RelationalAuthorizationTraversalMode as Mode,
};
use worth_relational::facade::identity::{EntityId, KindId, PartitionId, RelationId};
use worth_relational::facade::runtime::RelationalRuntime;
use worth_relational::facade::snapshots::SnapshotHandle;
use worth_relational::facade::symbols::ClientKey;
use worth_relational::facade::transactions::{
    CreateIntent, DeleteRelationIntent, EntityReference, MutationIntent, RecordRef,
    RelationAspectCreateIntent, RelationMutationIntent, WorkerIntentBatch,
};
use worth_testkit_relational::aspect_storage::publications::{
    begin_main_transaction, release_test_commit_snapshot,
};
use worth_testkit_relational::durable_publication::memory_runtime;
use worth_testkit_relational::ordinary_records::create_entity;
use worth_testkit_relational::shared_relational_certification_test_execution_policy::serial_request;

const ENTITY_KIND: KindId = KindId(1);
const RELATION_KIND: KindId = KindId(2);

fn create_relation(
    execution: &ExecutionRequest<'_, '_>,
    runtime: &RelationalRuntime,
    source: EntityId,
    target: EntityId,
    key: &str,
) -> RelationId {
    let mut tx = begin_main_transaction(runtime);
    tx.push_batch(
        WorkerIntentBatch::new("create-rel").push(MutationIntent::Create(
            CreateIntent::RelationAspects(RelationAspectCreateIntent {
                partition_id: PartitionId::main(),
                kind_id: RELATION_KIND,
                client_key: ClientKey::raw(key),
                source: EntityReference::Existing(source),
                target: EntityReference::Existing(target),
                aspect_patch: PortableRecordAspectPatch::new([]),
            }),
        )),
        execution.allocation_policy(),
    )
    .expect("stage relation create");
    let commit = tx.commit(execution, runtime).expect("commit relation create");
    let rel_id = commit
        .changed_records
        .iter()
        .find_map(|record| match record {
            RecordRef::Relation(id) => Some(*id),
            RecordRef::Entity(_) => None,
        })
        .expect("relation id recorded");
    release_test_commit_snapshot(runtime, &commit);
    rel_id
}

fn delete_relation(
    execution: &ExecutionRequest<'_, '_>,
    runtime: &RelationalRuntime,
    relation_id: RelationId,
) {
    let mut tx = begin_main_transaction(runtime);
    tx.push_batch(
        WorkerIntentBatch::new("delete-rel").push(MutationIntent::Relation(
            RelationMutationIntent::Delete(DeleteRelationIntent { relation_id }),
        )),
        execution.allocation_policy(),
    )
    .expect("stage relation delete");
    let commit = tx.commit(execution, runtime).expect("commit relation delete");
    release_test_commit_snapshot(runtime, &commit);
}

fn current_snapshot(runtime: &RelationalRuntime) -> SnapshotHandle {
    let (_, basis) = runtime
        .observe_branch(&runtime.main_branch_identity())
        .expect("observe main branch");
    runtime
        .snapshots()
        .snapshot_for_observation(&basis.observation())
        .expect("open snapshot for observation")
}

fn observe_reach(
    execution: &ExecutionRequest<'_, '_>,
    runtime: &RelationalRuntime,
    snap: &SnapshotHandle,
    principal: EntityId,
    allow: Vec<RelationalAuthorizationPathPlan>,
    deny: Vec<RelationalAuthorizationPathPlan>,
) -> RelationalAuthorizationSubjectReach {
    let plan = RelationalAuthorizationSubjectReachPlan::try_new(
        snap.clone(),
        principal,
        ENTITY_KIND,
        ENTITY_KIND,
        allow,
        deny,
    )
    .unwrap();
    runtime.observe_subject_reach(plan, execution).unwrap()
}

fn observe_matched(
    execution: &ExecutionRequest<'_, '_>,
    runtime: &RelationalRuntime,
    snap: &SnapshotHandle,
    principal: EntityId,
    scope: EntityId,
    path: RelationalAuthorizationPathPlan,
) -> bool {
    let plan = RelationalAuthorizationObservationPlan::try_new(
        snap.clone(),
        principal,
        scope,
        ENTITY_KIND,
        ENTITY_KIND,
        [path],
    )
    .unwrap();
    runtime
        .observe_authorization(plan, execution)
        .unwrap()
        .paths()[0]
        .matched()
}

fn transitive_step(
    direction: Direction,
    include_self: bool,
    max_depth: u32,
) -> RelationalAuthorizationTraversal {
    RelationalAuthorizationTraversal::with_mode(
        RELATION_KIND,
        ENTITY_KIND,
        ENTITY_KIND,
        direction,
        Mode::Transitive {
            include_self,
            max_depth,
        },
    )
}

fn all_step(direction: Direction) -> RelationalAuthorizationTraversal {
    RelationalAuthorizationTraversal::with_mode(
        RELATION_KIND,
        ENTITY_KIND,
        ENTITY_KIND,
        direction,
        Mode::All,
    )
}

fn single_step(direction: Direction) -> RelationalAuthorizationTraversal {
    RelationalAuthorizationTraversal::new(RELATION_KIND, ENTITY_KIND, ENTITY_KIND, direction)
}

#[test]
fn transitive_plan_rejects_invalid_depth_and_non_self_relation() {
    let host_request = serial_request();
    let execution = &ExecutionRequest::serial(&host_request);
    let runtime = memory_runtime();
    let a = create_entity(execution, &runtime, "a");
    let snap = current_snapshot(&runtime);

    for bad_depth in [0, Mode::MAXIMUM_TRANSITIVE_DEPTH + 1] {
        let path = RelationalAuthorizationPathPlan::new(
            [transitive_step(Direction::Forward, true, bad_depth)],
            [],
        );
        let err = RelationalAuthorizationObservationPlan::try_new(
            snap.clone(),
            a,
            a,
            ENTITY_KIND,
            ENTITY_KIND,
            [path],
        )
        .expect_err("out-of-range transitive depth must be rejected");
        assert!(matches!(
            err,
            RelationalAuthorizationPlanDenial::InvalidTransitiveTraversal { .. }
        ));
    }

    let non_self = RelationalAuthorizationTraversal::with_mode(
        RELATION_KIND,
        KindId(10),
        KindId(11),
        Direction::Forward,
        Mode::Transitive {
            include_self: true,
            max_depth: 4,
        },
    );
    let err = RelationalAuthorizationObservationPlan::try_new(
        snap.clone(),
        a,
        a,
        KindId(10),
        KindId(11),
        [RelationalAuthorizationPathPlan::new([non_self], [])],
    )
    .expect_err("transitive step on non-self relation must be rejected");
    assert!(matches!(
        err,
        RelationalAuthorizationPlanDenial::InvalidTransitiveTraversal { .. }
    ));
    let _ = runtime.snapshots().release_snapshot(&snap);
}

#[test]
fn transitive_reflexive_and_strict_handle_cycles_and_depth_ceiling() {
    let host_request = serial_request();
    let execution = &ExecutionRequest::serial(&host_request);
    let runtime = memory_runtime();

    let u = create_entity(execution, &runtime, "u");
    let g1 = create_entity(execution, &runtime, "g1");
    let g2 = create_entity(execution, &runtime, "g2");
    let g3 = create_entity(execution, &runtime, "g3");
    let isolated = create_entity(execution, &runtime, "isolated");
    let self_loop = create_entity(execution, &runtime, "self-loop");

    create_relation(execution, &runtime, u, g1, "e1");
    create_relation(execution, &runtime, g1, g2, "e2");
    create_relation(execution, &runtime, g2, g3, "e3");
    create_relation(execution, &runtime, g2, g1, "cycle");
    create_relation(execution, &runtime, self_loop, self_loop, "loop");

    let snap = current_snapshot(&runtime);

    let refl_d2 =
        RelationalAuthorizationPathPlan::new([transitive_step(Direction::Forward, true, 2)], []);
    let reach_d2 = observe_reach(execution, &runtime, &snap, u, vec![refl_d2], vec![]);
    assert_eq!(
        reach_d2.evaluation_mode(),
        RelationalAuthorizationEvaluationMode::FixedPointTabulated
    );
    assert_eq!(reach_d2.scopes(), &BTreeSet::from([u, g1, g2]));

    let refl_d3 =
        RelationalAuthorizationPathPlan::new([transitive_step(Direction::Forward, true, 3)], []);
    let reach_d3 = observe_reach(execution, &runtime, &snap, u, vec![refl_d3], vec![]);
    assert_eq!(reach_d3.scopes(), &BTreeSet::from([u, g1, g2, g3]));

    let strict_d4 =
        RelationalAuthorizationPathPlan::new([transitive_step(Direction::Forward, false, 4)], []);
    for (start, expected) in [
        (u, BTreeSet::from([g1, g2, g3])),
        (g1, BTreeSet::from([g1, g2, g3])),
        (self_loop, BTreeSet::from([self_loop])),
        (isolated, BTreeSet::new()),
    ] {
        let reach = observe_reach(
            execution,
            &runtime,
            &snap,
            start,
            vec![strict_d4.clone()],
            vec![],
        );
        assert_eq!(reach.scopes(), &expected);
        for candidate in [u, g1, g2, g3, isolated, self_loop] {
            let matched = observe_matched(
                execution,
                &runtime,
                &snap,
                start,
                candidate,
                strict_d4.clone(),
            );
            assert_eq!(matched, expected.contains(&candidate));
        }
    }
    let _ = runtime.snapshots().release_snapshot(&snap);
}

#[test]
fn through_all_fails_closed_when_vacuous_or_partial_and_invalidates_on_new_requirement() {
    let host_request = serial_request();
    let execution = &ExecutionRequest::serial(&host_request);
    let runtime = memory_runtime();

    let u = create_entity(execution, &runtime, "u");
    let c1 = create_entity(execution, &runtime, "c1");
    let c2 = create_entity(execution, &runtime, "c2");
    let c3 = create_entity(execution, &runtime, "c3");
    let doc_empty = create_entity(execution, &runtime, "doc_empty");
    let doc_ok = create_entity(execution, &runtime, "doc_ok");
    let doc_partial = create_entity(execution, &runtime, "doc_partial");

    create_relation(execution, &runtime, u, c1, "holds-c1");
    create_relation(execution, &runtime, u, c2, "holds-c2");
    let req_c1 = create_relation(execution, &runtime, c1, doc_ok, "req-c1");
    create_relation(execution, &runtime, c2, doc_ok, "req-c2");
    create_relation(execution, &runtime, c1, doc_partial, "req-p1");
    create_relation(execution, &runtime, c3, doc_partial, "req-p3");

    let path = RelationalAuthorizationPathPlan::new(
        [single_step(Direction::Forward), all_step(Direction::Forward)],
        [],
    );

    let snap1 = current_snapshot(&runtime);
    let reach1 = observe_reach(execution, &runtime, &snap1, u, vec![path.clone()], vec![]);
    assert_eq!(
        reach1.evaluation_mode(),
        RelationalAuthorizationEvaluationMode::AcyclicMemoized
    );
    assert_eq!(reach1.scopes(), &BTreeSet::from([doc_ok]));
    for (doc, expected) in [(doc_empty, false), (doc_ok, true), (doc_partial, false)] {
        assert_eq!(
            observe_matched(execution, &runtime, &snap1, u, doc, path.clone()),
            expected
        );
    }
    let _ = runtime.snapshots().release_snapshot(&snap1);

    create_relation(execution, &runtime, c3, doc_ok, "req-c3");
    let snap2 = current_snapshot(&runtime);
    let reach2 = observe_reach(execution, &runtime, &snap2, u, vec![path.clone()], vec![]);
    assert!(reach2.is_empty());
    let _ = runtime.snapshots().release_snapshot(&snap2);

    delete_relation(execution, &runtime, req_c1);
    create_relation(execution, &runtime, u, c3, "holds-c3");
    let snap3 = current_snapshot(&runtime);
    let reach3 = observe_reach(execution, &runtime, &snap3, u, vec![path], vec![]);
    assert_eq!(reach3.scopes(), &BTreeSet::from([doc_ok, doc_partial]));
    let _ = runtime.snapshots().release_snapshot(&snap3);
}

#[test]
fn subject_reach_enforces_deny_dominance_and_outsider_short_circuit() {
    let host_request = serial_request();
    let execution = &ExecutionRequest::serial(&host_request);
    let runtime = memory_runtime();

    let alice = create_entity(execution, &runtime, "alice");
    let outsider = create_entity(execution, &runtime, "outsider");
    let g1 = create_entity(execution, &runtime, "g1");
    let doc1 = create_entity(execution, &runtime, "doc1");
    let doc2 = create_entity(execution, &runtime, "doc2");

    create_relation(execution, &runtime, alice, g1, "member");
    create_relation(execution, &runtime, g1, doc1, "grants-1");
    create_relation(execution, &runtime, g1, doc2, "grants-2");
    create_relation(execution, &runtime, alice, doc2, "blocked");

    let allow = RelationalAuthorizationPathPlan::new(
        [
            single_step(Direction::Forward),
            single_step(Direction::Forward),
        ],
        [],
    );
    let deny = RelationalAuthorizationPathPlan::new([single_step(Direction::Forward)], []);
    let snap = current_snapshot(&runtime);

    let alice_reach = observe_reach(
        execution,
        &runtime,
        &snap,
        alice,
        vec![allow.clone()],
        vec![deny.clone()],
    );
    assert_eq!(alice_reach.scopes(), &BTreeSet::from([doc1]));
    assert!(!alice_reach.short_circuited_empty());
    assert_eq!(alice_reach.counters().paths_evaluated, 2);

    let outsider_reach = observe_reach(execution, &runtime, &snap, outsider, vec![allow], vec![deny]);
    assert!(outsider_reach.is_empty());
    assert!(outsider_reach.short_circuited_empty());
    assert_eq!(outsider_reach.counters().paths_evaluated, 1);
    let _ = runtime.snapshots().release_snapshot(&snap);
}
