//! History behind a merged branch that a reader holds while it is released.
use super::*;

/// The walk stops at the held ancestor, not at the merged commit above it, and
/// must resume from there once the reader lets go.
#[test]
fn a_held_ancestor_of_a_released_merge_source_is_released_later() {
    let funding = crate::test_execution_policy::serial_request();
    let request = ExecutionRequest::serial(&funding);
    let mut f = Fixture::journal(&request);
    let main = root(&mut f, &request);
    let held = sibling(&f, &request, &main, "side");
    let ancestor = held.selected_commit().clone();
    performed(publish(&f, &request, held.clone(), "above"));
    let observe = |of: &ProductBranchObservation| {
        f.world
            .observation_port()
            .observe_product_branch(of.branch_identity())
            .unwrap()
    };
    let side = observe(&held);
    let work = sibling(&f, &request, &main, "work");
    performed(publish(
        &f,
        &request,
        work.clone().merging(side.clone()).unwrap(),
        "merged",
    ));
    let merged = observe(&work);
    let (source, tip) = (
        side.selected_commit().clone(),
        merged.selected_commit().clone(),
    );
    let branches = f.world.branch_port();
    for branch in [&side, &merged] {
        drop(
            branches
                .retire_product_branch_with_request(branch, &request)
                .unwrap(),
        );
    }
    drop((side, merged, work));
    let recovery = f.world.recovery_port();
    let release = || {
        for from in [&source, &tip] {
            recovery
                .release_retired_branch_history_with_request(from, &request)
                .unwrap();
        }
    };
    release();
    let retained = || {
        recovery
            .retained_commits(&[tip.clone(), source.clone(), ancestor.clone()])
            .unwrap()
    };
    assert_eq!(retained(), [ancestor.clone()], "only what the reader holds");
    drop(held);
    release();
    assert_eq!(retained(), [], "and nothing once the reader lets go");
    drop(main);
    f.finish(&request);
}
