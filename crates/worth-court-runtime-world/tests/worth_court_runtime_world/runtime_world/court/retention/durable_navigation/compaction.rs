//! A branch that took steps, then retired and had its history released,
//! still lets the Home reopen: its steps and commits are disposed together.
use super::*;

fn sibling(
    f: &Fixture,
    request: &ExecutionRequest<'_, '_>,
    source: &ProductBranchObservation,
) -> ProductBranchObservation {
    let intent = ProductBranchCreationIntent::from_source(
        "side",
        ProductBranchCreationPlans::new(
            RelationalBranchCreationPlan::ForkExact {
                target: worth_relational::facade::history::BranchId("side-native".into()),
            },
            SignalBranchCreationPlan::ReuseExact,
        ),
    )
    .unwrap();
    let created = f
        .world
        .branch_port()
        .create_home_product_branch(
            request,
            RuntimeWorldHomeBranchCreationRequest::new(
                source.clone(),
                f.recorder.program_source(source),
                intent,
            ),
            &RuntimeWorldCancellationSource::new().token(),
        )
        .unwrap();
    match created {
        RuntimeWorldBranchCreationOutcome::Performed(branch) => branch,
        other => panic!("sibling: {other:?}"),
    }
}

/// Publish one entity on a non-root reference and observe its new head.
fn publish_on(
    f: &Fixture,
    request: &ExecutionRequest<'_, '_>,
    expected: ProductBranchObservation,
    entity: &str,
) -> ProductBranchObservation {
    let branch = expected.branch_identity().clone();
    publish(f, request, expected, entity);
    f.world
        .observation_port()
        .observe_product_branch(&branch)
        .unwrap()
}

#[test]
fn a_retired_branch_whose_steps_history_released_still_reopens() {
    let funding = crate::test_execution_policy::serial_request();
    let request = ExecutionRequest::serial(&funding);
    let mut f = Fixture::journal(&request);
    let _ = three_commits(&mut f, &request);
    let main = head(&f);
    let side = sibling(&f, &request, &main);
    let first = publish_on(&f, &request, side, "side-first");
    let second = publish_on(&f, &request, first.clone(), "side-second");
    let undone = step_to(&f, &request, &second, at(&first).0).unwrap();
    let redone = step_to(&f, &request, &undone, at(&second).0).unwrap();
    let source = redone.selected_commit().clone();
    f.world
        .branch_port()
        .retire_product_branch_with_request(&redone, &request)
        .unwrap();
    drop((first, second, undone, redone));
    f.world
        .recovery_port()
        .release_retired_branch_history_with_request(&source, &request)
        .unwrap();
    f.world
        .recovery_port()
        .retire_changed_history_with_request(&request)
        .unwrap();
    let kept = f
        .world
        .recovery_port()
        .retained_commits(std::slice::from_ref(&source))
        .unwrap();
    assert!(kept.is_empty(), "the released branch's commits are retired");
    let expected = at(&main);
    drop(main);

    let f = f.reopen(&request);
    let reopened = head(&f);
    assert_eq!(at(&reopened), expected);
    owners_agree(&f, &reopened);
    let next = publish(&f, &request, reopened, "after-reopen");
    owners_agree(&f, &next);
    drop(next);
    f.finish(&request);
}
