use super::super::owner_evidence::journey::Journey;
use super::*;
use std::{num::NonZeroUsize, sync::Arc};
use worth_execution::{
    CancellationSource, ExecutionAuthority, ExecutionAuthorityConfig, LeaseRequest, MapKernelStop,
    WorkCeilingDenial,
};

#[test]
fn cancelled_leased_retirement_stops_before_contacting_the_pending_medium() {
    let funding = crate::test_execution_policy::serial_request();
    let setup = ExecutionRequest::serial(&funding);
    let authority = Arc::new(
        ExecutionAuthority::try_construct(ExecutionAuthorityConfig {
            max_workers: NonZeroUsize::MIN,
            charged_memory_bytes: None,
        })
        .unwrap(),
    );
    let mut fixture = Fixture::leased_journal(&setup, authority);
    let root = root(&mut fixture, &setup);
    let original_commit = root.selected_commit().clone();
    let root_branch = root.branch_identity().clone();
    let mut journey = Journey::from_fixture(fixture);
    journey.advance(&setup, root, 1);
    let fixture = journey.fixture;
    let source = fixture
        .world
        .observation_port()
        .observe_product_branch(&root_branch)
        .unwrap();
    let RuntimeWorldBranchCreationOutcome::Performed(child) =
        create(&fixture, &setup, &source, "retirement-child", false, false)
    else {
        panic!("durable child must exist before testing its retirement");
    };

    let RuntimeWorldExecutionPlacement::Leased { authority, policy } =
        fixture.world.execution_placement()
    else {
        panic!("fixture must install leased execution");
    };
    let cancellation = CancellationSource::new();
    let lease = authority
        .request_lease(LeaseRequest {
            policy,
            cancellation: cancellation.token(),
            deadline: None,
        })
        .unwrap();
    cancellation.cancel();
    let execution = ExecutionRequest::leased(&lease);

    let original_calls = fixture.recorder.subjects.lock().unwrap().len();
    fixture.recorder.hold_publication(true);
    assert!(matches!(
        fixture
            .world
            .branch_port()
            .retire_product_branch_with_request(&child, &execution),
        Err(RuntimeWorldServiceDenial::Denied(
            RuntimeWorldBranchRetirementDenial::Request(WorkCeilingDenial::Stopped(
                MapKernelStop::Cancelled
            ))
        ))
    ));
    assert!(matches!(
        fixture
            .world
            .recovery_port()
            .retire_changed_history_with_request(&execution),
        Err(HistoryReclamationDenial::Request(
            WorkCeilingDenial::Stopped(MapKernelStop::Cancelled)
        ))
    ));
    assert_eq!(
        fixture.recorder.subjects.lock().unwrap().len(),
        original_calls
    );

    drop(lease);
    fixture.recorder.hold_publication(false);
    let report = fixture
        .world
        .branch_port()
        .retire_product_branch_with_request(&child, &setup)
        .unwrap();
    assert!(report.owner_retirement_work().is_empty());
    drop((source, child));
    assert_eq!(
        fixture
            .world
            .recovery_port()
            .retire_changed_history_with_request(&setup)
            .unwrap(),
        [original_commit],
        "the same stopped walk had real history to reclaim"
    );
    fixture.finish(&setup);
}
