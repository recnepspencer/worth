use super::*;
use worth_execution::ExecutionRequest;

#[test]
fn an_archived_memory_branch_installs_both_forks_from_its_exact_head() {
    let request = crate::test_execution_policy::serial_request();
    let execution = ExecutionRequest::serial(&request);
    let court = CompositeSupplyChainCourt::compile();
    let root = court.bootstrap();
    let branches = court.world.branch_port();
    let token = RuntimeWorldCancellationSource::new().token();
    let RuntimeWorldBranchCreationOutcome::Performed(source) = branches
        .create_product_branch(
            &execution,
            root.clone(),
            ProductBranchCreationIntent::from_source("archive", plans(false, false, "archive"))
                .unwrap(),
            &token,
        )
        .unwrap()
    else {
        panic!("the archive source must retain both component bases");
    };
    let occurrence = source.lifecycle_incarnation();
    let archive = branches.archive_branch(&execution, occurrence).unwrap();
    drop(source);
    let archived = branches
        .observe_archived_branch(&execution, occurrence)
        .unwrap();
    assert!(archive.matches_observation(&archived));

    let retained = branches
        .admit_retained_branch_source_with_request(&execution, &archived)
        .unwrap();
    let RuntimeWorldBranchCreationOutcome::Performed(child) = branches
        .create_product_branch_from_retained_source(
            &execution,
            retained,
            ProductBranchCreationIntent::from_source("restored", plans(true, true, "restored"))
                .unwrap(),
            &token,
        )
        .unwrap()
    else {
        panic!("both forks must install as a serving product branch");
    };
    assert_eq!(court.observe(&child), child);
    assert_eq!(
        child.basis().relational_basis().identity().branch_id(),
        &BranchId("restored".into())
    );
    assert_ne!(
        child.basis().signal_basis().branch_id(),
        archived.basis().signal_basis().branch_id()
    );
    assert_eq!(
        court
            .records
            .read(&execution, child.basis().relational_basis())
            .records,
        expected("4")
    );
    assert_eq!(
        branches
            .observe_archived_branch(&execution, occurrence)
            .unwrap(),
        archived
    );
    let retired = branches
        .retire_product_branch_with_request(&child, &execution)
        .unwrap();
    assert_eq!(retired.owner_retirement_work().len(), 2);
    drop(retired);
    drop((root, archived, child));
    court.finish();
}
