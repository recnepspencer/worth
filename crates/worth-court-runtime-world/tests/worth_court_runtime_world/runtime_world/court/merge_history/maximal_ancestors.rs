//! Merge bases over the commits a live World retains.
use super::*;

fn bases(
    court: &Court,
    request: &ExecutionRequest<'_, '_>,
    target: &ProductBranchObservation,
    source: &ProductBranchObservation,
) -> (Vec<CompositeCommitIdentity>, usize) {
    let found = court
        .world
        .branch_port()
        .merge_bases(request, target, source)
        .unwrap();
    let mut commits: Vec<_> = found
        .commits()
        .map(|commit| commit.identity().clone())
        .collect();
    commits.sort_by_key(CompositeCommitIdentity::ordinal);
    (commits, found.visited())
}

#[test]
fn a_criss_cross_has_both_of_its_merge_bases() {
    let funding = crate::test_execution_policy::serial_request();
    let request = ExecutionRequest::serial(&funding);
    let court = Court::compile();
    let root = court.bootstrap();
    let side = publish(&court, &fork(&court, &request, &root, "side"), "7");
    let main = publish(&court, &root, "5");
    let (one, _) = bases(&court, &request, &main, &side);
    assert_eq!(one, [root.selected_commit().clone()]);

    let crossed_main = merge(&court, &main, &side, "9");
    let crossed_side = merge(&court, &side, &main, "10");
    let (two, _) = bases(&court, &request, &crossed_main, &crossed_side);
    let mut expected = vec![
        main.selected_commit().clone(),
        side.selected_commit().clone(),
    ];
    expected.sort_by_key(CompositeCommitIdentity::ordinal);
    assert_eq!(
        two, expected,
        "root is a common ancestor, but not a maximal one"
    );
    let (swapped, _) = bases(&court, &request, &crossed_side, &crossed_main);
    assert_eq!(swapped, expected);

    let settled = merge(&court, &crossed_main, &crossed_side, "11");
    let (one, _) = bases(&court, &request, &settled, &crossed_side);
    assert_eq!(one, [crossed_side.selected_commit().clone()]);
    close(&court, &request, &[&side]);
    drop((root, side, main, crossed_main, crossed_side, settled));
    court.finish();
}

/// Adding history behind a shared base leaves the walk bounded by the two suffixes.
#[test]
fn history_behind_the_answer_does_not_expand_the_walk() {
    let visited = |behind: usize, changed: usize| {
        let funding = crate::test_execution_policy::serial_request();
        let request = ExecutionRequest::serial(&funding);
        let court = Court::compile();
        let mut main = court.bootstrap();
        for amount in 0..behind {
            main = publish(&court, &main, &format!("{}", 5 + amount % 2));
        }
        let base = main.clone();
        let mut side = fork(&court, &request, &base, "side");
        for amount in 0..changed {
            main = publish(&court, &main, &format!("{}", 7 + amount % 2));
            side = publish(&court, &side, &format!("{}", 9 + amount % 2));
        }
        let (found, visited) = bases(&court, &request, &main, &side);
        assert_eq!(found, [base.selected_commit().clone()]);
        close(&court, &request, &[&side]);
        drop((main, base, side));
        court.finish();
        visited
    };
    for changed in [3, 6] {
        let bound = 2 * changed + 2;
        assert!(visited(2, changed) <= bound);
        assert!(visited(24, changed) <= bound);
    }
}

#[test]
fn a_walk_past_its_budget_refuses_instead_of_answering() {
    let funding = crate::test_execution_policy::serial_request();
    let request = ExecutionRequest::serial(&funding);
    let court = Court::compile();
    let root = court.bootstrap();
    let side = publish(&court, &fork(&court, &request, &root, "side"), "7");
    let main = publish(&court, &root, "5");
    use worth_foundational::facade::{
        DeterminismContract, ExecutionBudget, ExecutionPosture, ExecutionRequestPolicy,
    };
    let policy = ExecutionRequestPolicy::new(
        ExecutionPosture::Serial,
        DeterminismContract::CanonicalBitwise,
        ExecutionBudget::new(NonZeroUsize::MIN, None, Some(1)),
    );
    let limited = worth_execution::SerialRequest::from_policy(
        &policy,
        worth_execution::CancellationSource::new().token(),
        None,
    );
    assert!(matches!(
        court
            .world
            .branch_port()
            .merge_bases(&ExecutionRequest::serial(&limited), &main, &side),
        Err(RuntimeWorldServiceDenial::Denied(
            CompositeMergeBaseDenial::Catalog(CompositeHistoryCatalogDenial::InspectionRequest(
                worth_execution::WorkCeilingDenial::Stopped(
                    worth_execution::MapKernelStop::WorkCeiling
                )
            ))
        ))
    ));
    let chain = court.world.branch_port().fast_forward_relation(
        &request,
        &root,
        &side,
        NonZeroUsize::new(1),
    );
    assert!(matches!(
        chain,
        Err(RuntimeWorldServiceDenial::Denied(
            CompositeMergeBaseDenial::WalkBudgetExhausted
        ))
    ));
    close(&court, &request, &[&side]);
    drop((chain, root, side, main));
    court.finish();
}
