use super::*;

#[test]
fn archived_branch_reopens_with_its_head_and_a_live_descendant() {
    let directory = tempfile::tempdir().unwrap();
    let request = crate::workload::serial_request();
    let execution = ExecutionRequest::serial(&request);
    let fixture = open_home(directory.path(), &execution);
    let bootstrap = fixture.bootstrap_root(&execution);
    let primary = publish_round(&fixture, &execution, bootstrap.product_branch().clone(), 0);
    drop(bootstrap);
    let parent = create_branch(&fixture, &execution, &primary, "archive-parent", true, true);
    let child = create_branch(&fixture, &execution, &parent, "archive-child", true, true);
    let port = fixture.home.world().branch_port();
    assert!(matches!(
        port.archive_branch(&execution, primary.lifecycle_incarnation()),
        Err(RuntimeWorldBranchArchiveDenial::PrimaryBranch)
    ));
    let checkout = port
        .check_out_branch(&execution, parent.lifecycle_incarnation())
        .unwrap();
    assert!(matches!(
        port.archive_branch(&execution, checkout.occurrence()),
        Err(RuntimeWorldBranchArchiveDenial::ActiveBranch)
    ));
    drop(checkout);
    let cancelled = worth_execution::CancellationSource::new();
    let stopped = request.clone().with_cancellation(cancelled.token());
    cancelled.cancel();
    assert!(matches!(
        port.archive_branch(
            &ExecutionRequest::serial(&stopped),
            parent.lifecycle_incarnation()
        ),
        Err(RuntimeWorldBranchArchiveDenial::Request(_))
    ));
    let archived = port
        .archive_branch(&execution, parent.lifecycle_incarnation())
        .unwrap();
    assert_eq!(archived.selected_commit(), parent.selected_commit());
    assert!(matches!(
        port.archive_branch(&execution, parent.lifecycle_incarnation()),
        Err(RuntimeWorldBranchArchiveDenial::AlreadyArchived)
    ));
    let child = publish_round(&fixture, &execution, child, 1);
    let child_commit = child.selected_commit().ordinal();
    let parent_commit = parent.selected_commit().ordinal();
    let child_history = ancestry(&fixture, &execution, child.lifecycle_incarnation());
    drop((archived, child, parent, primary));
    super::super::world_occurrence_readmission::close(fixture.home, &execution);

    let reopened = open_home(directory.path(), &execution);
    let observations = reopened.home.world().observation_port();
    let inventory = observations.installed_product_branches(&execution).unwrap();
    let lookup = |name| {
        inventory
            .branches()
            .iter()
            .find(|branch| branch.branch_identity().name().as_str() == name)
            .unwrap()
    };
    let archived = lookup("archive-parent");
    assert!(archived.is_archived());
    assert_eq!(archived.selected_commit().ordinal(), parent_commit);
    assert!(matches!(
        observations.observe_product_branch_occurrence(archived.lifecycle_incarnation()),
        Err(RuntimeWorldServiceDenial::Denied(
            RuntimeWorldBranchAdmissionDenial::RetiredBranch
        ))
    ));
    let child = lookup("archive-child");
    assert!(!child.is_archived());
    assert_eq!(child.selected_commit().ordinal(), child_commit);
    assert!(observations
        .observe_product_branch_occurrence(child.lifecycle_incarnation())
        .is_ok());
    assert_eq!(
        ancestry(&reopened, &execution, child.lifecycle_incarnation()),
        child_history
    );
    super::super::world_occurrence_readmission::close(reopened.home, &execution);
}

fn ancestry(
    fixture: &world_home::WorldHomeFixture,
    execution: &ExecutionRequest<'_, '_>,
    branch: ProductBranchIncarnation,
) -> Vec<u64> {
    fixture
        .home
        .world()
        .observation_port()
        .trace_product_branch_ancestry(execution, branch, None)
        .unwrap()
        .commits()
        .map(|commit| commit.identity().ordinal())
        .collect()
}

#[test]
fn the_selected_world_root_cannot_be_archived_after_adoption() {
    let directory = tempfile::tempdir().unwrap();
    let request = crate::workload::serial_request();
    let execution = ExecutionRequest::serial(&request);
    let fixture = open_home(directory.path(), &execution);
    let bootstrap = fixture.bootstrap_root(&execution);
    let primary = publish_round(&fixture, &execution, bootstrap.product_branch().clone(), 0);
    drop(bootstrap);
    let child = create_branch(&fixture, &execution, &primary, "active-root", true, true);
    let port = fixture.home.world().branch_port();
    port.adopt_product_root(&execution, &primary, &child)
        .unwrap();
    assert!(matches!(
        port.archive_branch(&execution, child.lifecycle_incarnation()),
        Err(RuntimeWorldBranchArchiveDenial::ActiveBranch)
    ));
    assert_eq!(
        port.root_product_occurrence(),
        Some(child.lifecycle_incarnation())
    );
    drop((primary, child));
    super::super::world_occurrence_readmission::close(fixture.home, &execution);
}
