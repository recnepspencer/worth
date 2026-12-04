//! Transitive and universal prohibitions on real committed graphs.
use worth_execution::{
    CancellationToken, ExecutionRequest, LeaseDenial, SerialMemoryBudget, SerialRequest,
    WorkCeilingDenial,
};
use worth_relational::facade::authorization::{
    RelationalAuthorizationObservationDenial as Denial, RelationalAuthorizationPathPlan,
    RelationalAuthorizationSubjectReachPlan, RelationalAuthorizationTraversal,
    RelationalAuthorizationTraversalDirection as Direction,
    RelationalAuthorizationTraversalMode as Mode,
};
use worth_relational::facade::identity::KindId;
use worth_testkit_relational::shared_relational_certification_test_execution_policy::serial_request;

use super::authorization_reachability_oracle::build_graph;

const ENTITY: KindId = KindId(1);
const EDGE: KindId = KindId(2);

fn path(modes: &[Mode]) -> RelationalAuthorizationPathPlan {
    RelationalAuthorizationPathPlan::new(
        modes.iter().map(|&mode| {
            RelationalAuthorizationTraversal::with_mode(
                EDGE,
                ENTITY,
                ENTITY,
                Direction::Forward,
                mode,
            )
        }),
        [],
    )
}

fn transitive(max_depth: u32) -> Mode {
    Mode::Transitive {
        include_self: false,
        max_depth,
    }
}

#[test]
fn a_transitive_prohibition_overrides_direct_and_transitive_grants() {
    let host = serial_request();
    let execution = &ExecutionRequest::serial(&host);
    // Scope 3 is both directly reachable and reachable through a diamond.
    let (runtime, entities, snapshot) = build_graph(
        execution,
        5,
        &[(0, 1), (0, 2), (0, 3), (1, 3), (2, 3), (3, 4)],
    );
    let observe = |allow: Mode, deny: &[Mode]| {
        let plan = RelationalAuthorizationSubjectReachPlan::try_new(
            snapshot.clone(),
            entities[0],
            ENTITY,
            ENTITY,
            [path(&[allow])],
            [path(deny)],
        )
        .unwrap();
        runtime.observe_subject_reach(plan, execution)
    };
    for allow in [Mode::Single, transitive(4)] {
        let reach = observe(allow, &[Mode::Single, transitive(3)]).unwrap();
        assert_eq!(
            reach.scopes(),
            &[entities[1], entities[2]].into_iter().collect()
        );
        let stopped = observe(allow, &[Mode::Single, transitive(1)]).unwrap_err();
        assert_eq!(
            stopped,
            Denial::TransitiveDepthExhausted { maximum_depth: 1 }
        );
    }
    let _ = runtime.snapshots().release_snapshot(&snapshot);
}

#[test]
fn universal_prohibition_requires_every_predecessor_and_blocks_a_grant() {
    let host = serial_request();
    let execution = &ExecutionRequest::serial(&host);
    let (runtime, entities, snapshot) = build_graph(
        execution,
        7,
        &[(0, 1), (0, 2), (1, 3), (2, 3), (1, 4), (5, 4), (0, 6)],
    );
    let plan = RelationalAuthorizationSubjectReachPlan::try_new(
        snapshot.clone(),
        entities[0],
        ENTITY,
        ENTITY,
        [path(&[transitive(3)])],
        [path(&[Mode::Single, Mode::All])],
    )
    .unwrap();
    let reach = runtime.observe_subject_reach(plan, execution).unwrap();
    assert_eq!(
        reach.scopes(),
        &[entities[1], entities[2], entities[4], entities[6]]
            .into_iter()
            .collect(),
    );
    let _ = runtime.snapshots().release_snapshot(&snapshot);
}

// Two roots reach vertex 3 at different depths. Its outgoing adjacency
// must be shared across layers as well as between roots in the same layer.
const CONVERGENT_EDGES: [(usize, usize); 6] = [(0, 1), (0, 2), (1, 3), (2, 4), (4, 3), (3, 5)];

#[test]
fn convergent_roots_share_adjacency_across_layers() {
    let host = serial_request();
    let execution = &ExecutionRequest::serial(&host);
    let (runtime, entities, snapshot) = build_graph(execution, 6, &CONVERGENT_EDGES);
    let plan = RelationalAuthorizationSubjectReachPlan::try_new(
        snapshot.clone(),
        entities[0],
        ENTITY,
        ENTITY,
        [path(&[Mode::Single, transitive(4)])],
        [],
    )
    .unwrap();
    let reached = runtime.observe_subject_reach(plan, execution).unwrap();
    assert_eq!(reached.scopes(), &entities[3..].iter().copied().collect());
    assert!(reached.counters().relation_records_inspected <= CONVERGENT_EDGES.len());
    let _ = runtime.snapshots().release_snapshot(&snapshot);
}

#[test]
fn transitive_preparation_refuses_when_the_original_memory_budget_is_exhausted() {
    let host = serial_request();
    let execution = &ExecutionRequest::serial(&host);
    let (runtime, entities, snapshot) = build_graph(execution, 6, &CONVERGENT_EDGES);
    let plan = || {
        RelationalAuthorizationSubjectReachPlan::try_new(
            snapshot.clone(),
            entities[0],
            ENTITY,
            ENTITY,
            [path(&[Mode::Single])],
            [path(&[Mode::Single, transitive(4)])],
        )
        .unwrap()
    };
    assert!(runtime.observe_subject_reach(plan(), execution).is_ok());

    // This allowance fits the graph reads and witnesses when the closure
    // memo is free. Charging the memo under the same request must refuse.
    let memory = SerialMemoryBudget::new(Some(72 * 1024));
    let request = SerialRequest::from_memory(memory.clone(), CancellationToken::new(), None);
    let cause = runtime
        .observe_subject_reach(plan(), &ExecutionRequest::serial(&request))
        .unwrap_err();
    let Denial::Execution(cause) = cause else {
        panic!("expected memory refusal: {cause:?}")
    };
    assert!(
        matches!(
            cause.as_request_denial(),
            Some(WorkCeilingDenial::Admission(LeaseDenial::MemoryExhausted(
                _
            )))
        ),
        "{cause:?}"
    );
    assert_eq!(memory.charged_memory_bytes(), 0);
    let _ = runtime.snapshots().release_snapshot(&snapshot);
}
