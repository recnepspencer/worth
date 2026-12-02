//! A deny path takes single hops only. A bounded transitive step stops
//! matching past its depth and an `all` step stops matching on an empty
//! predecessor set; inside a deny either would silently let an allow grant.
use worth_execution::ExecutionRequest;
use worth_relational::facade::authorization::{
    RelationalAuthorizationPathPlan, RelationalAuthorizationPlanDenial,
    RelationalAuthorizationSubjectReachPlan, RelationalAuthorizationTraversal,
    RelationalAuthorizationTraversalDirection as Direction,
    RelationalAuthorizationTraversalMode as Mode,
};
use worth_relational::facade::identity::KindId;
use worth_testkit_relational::durable_publication::memory_runtime;
use worth_testkit_relational::ordinary_records::create_entity;
use worth_testkit_relational::shared_relational_certification_test_execution_policy::serial_request;

const ENTITY_KIND: KindId = KindId(1);
const RELATION_KIND: KindId = KindId(2);

fn step(mode: Mode) -> RelationalAuthorizationTraversal {
    RelationalAuthorizationTraversal::with_mode(
        RELATION_KIND,
        ENTITY_KIND,
        ENTITY_KIND,
        Direction::Forward,
        mode,
    )
}

#[test]
fn deny_paths_refuse_transitive_and_all_steps() {
    let host_request = serial_request();
    let execution = &ExecutionRequest::serial(&host_request);
    let runtime = memory_runtime();
    let principal = create_entity(execution, &runtime, "deny-principal");
    let (_, basis) = runtime
        .observe_branch(&runtime.main_branch_identity())
        .expect("observe main branch");
    let snapshot = runtime
        .snapshots()
        .snapshot_for_observation(&basis.observation())
        .expect("open snapshot for observation");
    let plan = |deny: Mode| {
        RelationalAuthorizationSubjectReachPlan::try_new(
            snapshot.clone(),
            principal,
            ENTITY_KIND,
            ENTITY_KIND,
            [RelationalAuthorizationPathPlan::new(
                [step(Mode::Single)],
                [],
            )],
            [RelationalAuthorizationPathPlan::new(
                [step(Mode::Single), step(deny)],
                [],
            )],
        )
    };
    let transitive = Mode::Transitive {
        include_self: false,
        max_depth: 3,
    };
    for mode in [transitive, Mode::All] {
        assert_eq!(
            plan(mode).err(),
            Some(
                RelationalAuthorizationPlanDenial::ExtendedTraversalInDenyPath {
                    path: 1,
                    traversal: 1,
                }
            ),
            "{mode:?}"
        );
    }
    assert!(plan(Mode::Single).is_ok());
    let _ = runtime.snapshots().release_snapshot(&snapshot);
}
