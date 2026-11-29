use super::super::owner_evidence::journey::Journey;
use super::*;
use std::{num::NonZeroUsize, sync::Arc};
use worth_execution::{
    CancellationSource, ExecutionAuthority, ExecutionAuthorityConfig, LeaseRequest, MapKernelStop,
    WorkCeilingDenial,
};

#[test]
fn archive_retry_reports_reopen_after_an_unresolved_archive() {
    let funding = crate::test_execution_policy::serial_request();
    let request = ExecutionRequest::serial(&funding);
    let mut fixture = Fixture::journal(&request);
    let root = root(&mut fixture, &request);
    let RuntimeWorldBranchCreationOutcome::Performed(child) =
        create(&fixture, &request, &root, "archive-child", false, false)
    else {
        panic!("the child must be installed before archival");
    };
    let RuntimeWorldBranchCreationOutcome::Performed(sibling) =
        create(&fixture, &request, &root, "archive-sibling", false, false)
    else {
        panic!("the sibling must be installed before archival");
    };
    let port = fixture.world.branch_port();

    fixture.recorder.undecide_next(false);
    assert!(matches!(
        port.archive_branch(&request, child.lifecycle_incarnation()),
        Err(RuntimeWorldBranchArchiveDenial::ReopenRequired)
    ));
    assert!(matches!(
        port.archive_branch(&request, child.lifecycle_incarnation()),
        Err(RuntimeWorldBranchArchiveDenial::ReopenRequired)
    ));
    assert!(matches!(
        port.archive_branch(&request, sibling.lifecycle_incarnation()),
        Err(RuntimeWorldBranchArchiveDenial::ReopenRequired)
    ));
}

#[test]
fn archive_requires_a_decision_for_retained_creation_custody_after_reopen() {
    use worth_execution::report::{Disposition, Reportable};

    let funding = crate::test_execution_policy::serial_request();
    let request = ExecutionRequest::serial(&funding);
    let mut fixture = Fixture::journal(&request);
    let root = root(&mut fixture, &request);
    let RuntimeWorldBranchCreationOutcome::Performed(child) =
        create(&fixture, &request, &root, "archive-child", false, false)
    else {
        panic!("the child must be installed before archival");
    };
    let name = child.branch_identity().name().clone();
    fixture.recorder.crash_after(1);
    let pending = create(&fixture, &request, &root, "undecided", true, false);
    assert!(matches!(
        pending,
        RuntimeWorldBranchCreationOutcome::ProductUnpublished(_)
    ));
    drop((pending, child, root));

    let fixture = fixture.reopen(&request);
    let inventory = fixture
        .world
        .observation_port()
        .installed_product_branches(&request)
        .unwrap();
    let occurrence = inventory
        .branches()
        .iter()
        .find(|branch| branch.branch_identity().name() == &name)
        .unwrap()
        .lifecycle_incarnation();
    let denial = fixture
        .world
        .branch_port()
        .archive_branch(&request, occurrence)
        .unwrap_err();
    assert!(matches!(
        denial,
        RuntimeWorldBranchArchiveDenial::RecoveryPending
    ));
    assert_eq!(denial.disposition(), Disposition::Escalate);
}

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

#[test]
fn an_archive_reopens_as_an_exact_retained_fork_source() {
    let funding = crate::test_execution_policy::serial_request();
    let request = ExecutionRequest::serial(&funding);
    let mut fixture = Fixture::journal(&request);
    let root = root(&mut fixture, &request);
    let RuntimeWorldBranchCreationOutcome::Performed(child) =
        create(&fixture, &request, &root, "retained-archive", false, false)
    else {
        panic!("the exact child must be installed");
    };
    let port = fixture.world.branch_port();
    let occurrence = child.lifecycle_incarnation();
    let original = child.durable_product_reference().unwrap().unwrap();
    assert!(port.observe_archived_branch(&request, occurrence).is_err());
    assert!(port
        .archive_branch(&request, occurrence)
        .unwrap()
        .matches_observation(&child));
    drop((root, child));

    let fixture = fixture.reopen(&request);
    {
        use worth_runtime_world::facade::WorldCheckpointBranchStatus;
        let history = fixture
            .world
            .inspection_port()
            .observe_program_activation_history(&request)
            .unwrap();
        assert_eq!(
            history
                .branch_status_for_commit(
                    original.selected_commit(),
                    original.branch().name(),
                    &request,
                )
                .unwrap(),
            Some((
                original.incarnation(),
                WorldCheckpointBranchStatus::Archived
            ))
        );
        assert!(!history.is_branch_retired(original.incarnation()));
    }
    let observation = fixture.world.observation_port();
    let inventory = observation.installed_product_branches(&request).unwrap();
    let archived = inventory
        .branches()
        .iter()
        .find(|entry| entry.branch_identity().name().as_str() == "retained-archive")
        .unwrap();
    assert!(archived.is_archived());
    let occurrence = archived.lifecycle_incarnation();
    assert!(observation
        .observe_product_branch_occurrence(occurrence)
        .is_err());
    let port = fixture.world.branch_port();
    let retained = port.observe_archived_branch(&request, occurrence).unwrap();
    assert_eq!(
        retained.durable_product_reference().unwrap().unwrap(),
        original
    );
    let source = port
        .admit_retained_branch_source_with_request(&request, &retained)
        .expect("archival preserves the exact historical fork basis");
    let intent = ProductBranchCreationIntent::from_source(
        "from-archive",
        ProductBranchCreationPlans::new(
            RelationalBranchCreationPlan::ForkExact {
                target: BranchId("from-archive-native".into()),
            },
            SignalBranchCreationPlan::ForkExact {
                target: worth_signal::facade::branch::validate_signal_branch_name(
                    "from-archive-signal",
                )
                .unwrap(),
            },
        ),
    )
    .unwrap();
    let outcome = port
        .create_home_product_branch(
            &request,
            RuntimeWorldHomeBranchCreationRequest::from_retained_source(
                source,
                fixture.recorder.program_source(&retained),
                intent,
            ),
            &RuntimeWorldCancellationSource::new().token(),
        )
        .expect("the archive can seed a new durable branch");
    let RuntimeWorldBranchCreationOutcome::Performed(fork) = outcome else {
        panic!("the exact archived source must fork both components");
    };
    assert_ne!(fork.lifecycle_incarnation(), occurrence);
    assert_eq!(fork.branch_identity().name().as_str(), "from-archive");
    drop((inventory, retained, fork));

    let fixture = fixture.reopen(&request);
    let inventory = fixture
        .world
        .observation_port()
        .installed_product_branches(&request)
        .unwrap();
    assert!(inventory.branches().iter().any(|branch| {
        branch.branch_identity().name().as_str() == "retained-archive" && branch.is_archived()
    }));
    assert!(inventory.branches().iter().any(|branch| {
        branch.branch_identity().name().as_str() == "from-archive" && !branch.is_archived()
    }));
    drop(inventory);
    fixture.finish(&request);
}
