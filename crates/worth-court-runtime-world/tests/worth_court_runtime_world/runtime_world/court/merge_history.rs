//! Multi-parent World history: what a merge records, and what it keeps.
use crate::court::ordinary_context::branches::plans;
use crate::court::ordinary_context::CompositeSupplyChainCourt as Court;
use std::num::NonZeroUsize;
use worth_execution::ExecutionRequest;
use worth_runtime_world::facade::*;

mod commit_ranges;
mod directed_patches;
mod maximal_ancestors;
mod merge_reach;
mod retained_parents_trace;
mod root_adoption_trace;
mod workspace_publication_continuity;

const WIDE: NonZeroUsize = NonZeroUsize::new(1_000).unwrap();

fn fork(
    court: &Court,
    request: &ExecutionRequest<'_, '_>,
    source: &ProductBranchObservation,
    name: &str,
) -> ProductBranchObservation {
    match court
        .world
        .branch_port()
        .create_product_branch(
            request,
            source.clone(),
            ProductBranchCreationIntent::from_source(name, plans(true, true, name)).unwrap(),
            &RuntimeWorldCancellationSource::new().token(),
        )
        .unwrap()
    {
        RuntimeWorldBranchCreationOutcome::Performed(branch) => branch,
        other => panic!("fork {name}: {other:?}"),
    }
}

/// End every fork, so the court's teardown finds nothing unresolved.
fn close(court: &Court, request: &ExecutionRequest<'_, '_>, names: &[&ProductBranchObservation]) {
    for branch in names {
        drop(
            court
                .world
                .branch_port()
                .retire_product_branch_with_request(&court.observe(branch), request)
                .unwrap(),
        );
    }
}

fn publish(
    court: &Court,
    head: &ProductBranchObservation,
    amount: &str,
) -> ProductBranchObservation {
    drop(court.publish_cargo(head, amount));
    court.observe(head)
}

fn merge(
    court: &Court,
    target: &ProductBranchObservation,
    source: &ProductBranchObservation,
    amount: &str,
) -> ProductBranchObservation {
    let merging = target.clone().merging(source.clone()).unwrap();
    publish(court, &merging, amount)
}

fn parents(
    court: &Court,
    head: &ProductBranchObservation,
) -> (
    Option<CompositeCommitIdentity>,
    Option<CompositeCommitIdentity>,
) {
    let traced = court
        .world
        .observation_port()
        .trace_product_branch_ancestry(
            &ExecutionRequest::serial(&crate::test_execution_policy::serial_request()),
            head.lifecycle_incarnation(),
            NonZeroUsize::new(1),
        )
        .unwrap();
    let commit = traced.commits().next().unwrap();
    assert_eq!(commit.identity(), head.selected_commit());
    (
        commit.parent().mainline().cloned(),
        commit.parent().merged_source().cloned(),
    )
}

#[test]
fn a_merge_records_both_parents_in_order_and_a_generation_above_each() {
    let funding = crate::test_execution_policy::serial_request();
    let request = ExecutionRequest::serial(&funding);
    let court = Court::compile();
    let root = court.bootstrap();
    assert_eq!(root.commit_generation(), 0);
    assert_eq!(parents(&court, &root), (None, None));
    let forked = fork(&court, &request, &root, "side");
    let side = publish(&court, &publish(&court, &forked, "7"), "8");
    let main = publish(&court, &root, "5");
    assert_eq!(main.commit_generation(), 1);
    assert_eq!(side.commit_generation(), 3);

    let merged = merge(&court, &main, &side, "9");
    assert_eq!(
        parents(&court, &merged),
        (
            Some(main.selected_commit().clone()),
            Some(side.selected_commit().clone())
        )
    );
    assert_eq!(merged.commit_generation(), 4, "one above its newest parent");
    assert_eq!(merged.branch_identity(), main.branch_identity());
    assert_eq!(
        court.observe(&side),
        side,
        "the merged branch does not move"
    );
    let next = publish(&court, &merged, "10");
    assert_eq!(next.commit_generation(), 5);
    assert_eq!(
        parents(&court, &next),
        (Some(merged.selected_commit().clone()), None)
    );
    close(&court, &request, &[&side]);
    drop((root, main, forked, side, merged, next));
    court.finish();
}

#[test]
fn a_merge_refuses_one_commit_twice_a_foreign_head_and_a_moved_target() {
    let court = Court::compile();
    let root = court.bootstrap();
    assert_eq!(
        root.clone().merging(root.clone()).unwrap_err(),
        ProductBranchMergeDenial::SameCommit
    );
    let other = Court::compile();
    let foreign = other.bootstrap();
    assert_eq!(
        root.clone().merging(foreign.clone()).unwrap_err(),
        ProductBranchMergeDenial::ForeignOwner
    );
    drop(foreign);
    other.finish();

    let funding = crate::test_execution_policy::serial_request();
    let request = ExecutionRequest::serial(&funding);
    let side = fork(&court, &request, &root, "side");
    let merging = root.clone().merging(side.clone()).unwrap();
    let prepared = court.prepare_cargo(&request, &merging, "6");
    let moved = publish(&court, &root, "5");
    let refused = court.world.publication_port().execute_without_signal(
        request,
        prepared,
        &RuntimeWorldCancellationSource::new().token(),
    );
    assert!(
        matches!(refused, RuntimeWorldPublicationOutcome::NoEffect(_)),
        "the mainline must still be the head: {refused:?}"
    );
    assert_eq!(court.observe(&root), moved, "and nothing moved");
    close(&court, &request, &[&side]);
    drop((refused, merging, root, side, moved));
    court.finish();
}

/// S5: the merged branch is closed, its history is released and every
/// unprotected commit is retired, yet the second parent stays readable.
#[test]
fn a_merged_source_outlives_its_branch_and_compaction() {
    let funding = crate::test_execution_policy::serial_request();
    let request = ExecutionRequest::serial(&funding);
    let court = Court::compile();
    let root = court.bootstrap();
    let side = publish(&court, &fork(&court, &request, &root, "side"), "7");
    let later = publish(&court, &fork(&court, &request, &side, "later"), "8");
    let merged = merge(&court, &publish(&court, &root, "5"), &side, "9");
    let source = side.selected_commit().clone();
    let recovery = court.world.recovery_port();

    let report = court
        .world
        .branch_port()
        .retire_product_branch_with_request(&side, &request)
        .unwrap();
    drop((report, side));
    recovery
        .release_retired_branch_history_with_request(&source, &request)
        .unwrap();
    let mut head = merged;
    for amount in ["10", "11", "12", "13"] {
        head = publish(&court, &head, amount);
    }
    let mut retired = recovery
        .retire_changed_history_with_request(&request)
        .unwrap();
    retired.extend(
        recovery
            .retire_unprotected_history_with_request(head.selected_commit(), &request)
            .unwrap(),
    );
    assert!(!retired.is_empty(), "ordinary interiors are retired");
    assert!(!retired.contains(&source));
    assert_eq!(
        recovery
            .retained_commits(std::slice::from_ref(&source))
            .unwrap(),
        std::slice::from_ref(&source)
    );
    let bases = court
        .world
        .branch_port()
        .merge_bases(&request, &head, &later)
        .unwrap();
    assert_eq!(
        bases
            .commits()
            .map(CompositeRuntimeWorldCommit::identity)
            .collect::<Vec<_>>(),
        [&source],
        "the walk still reaches the second parent"
    );
    drop(bases);
    close(&court, &request, &[&later]);
    drop((root, head, later));
    court.finish();
}

/// M8: a target reached only through a second parent never fast-forwards.
#[test]
fn only_a_first_parent_descendant_fast_forwards() {
    let funding = crate::test_execution_policy::serial_request();
    let request = ExecutionRequest::serial(&funding);
    let court = Court::compile();
    let root = court.bootstrap();
    let branches = court.world.branch_port();
    let side = publish(&court, &fork(&court, &request, &root, "side"), "7");
    let main = publish(&court, &root, "5");
    let merged = merge(&court, &main, &side, "9");
    let ahead = publish(&court, &fork(&court, &request, &merged, "ahead"), "10");
    let relation = |target, source| {
        branches
            .fast_forward_relation(&request, target, source, Some(WIDE))
            .unwrap()
            .relation()
    };
    assert_eq!(
        relation(&merged, &merged),
        FastForwardRelation::AlreadyCurrent
    );
    assert_eq!(relation(&main, &merged), FastForwardRelation::FastForward);
    assert_eq!(relation(&merged, &ahead), FastForwardRelation::FastForward);
    assert_eq!(
        relation(&side, &merged),
        FastForwardRelation::NotFirstParent,
        "side is an ancestor of the merge, but only by its second parent"
    );
    assert_eq!(
        relation(&ahead, &merged),
        FastForwardRelation::NotFirstParent
    );

    // Adoption is the fast-forward that moves the serving root.
    let refused = branches
        .adopt_product_root(&request, &merged, &side)
        .unwrap_err();
    assert!(
        matches!(refused, ProductRootAdoptionDenial::CandidateSourceMismatch),
        "{refused:?}"
    );
    assert_eq!(court.observe(&root), merged, "the root did not move");
    close(&court, &request, &[&side, &ahead]);
    drop((root, side, main, merged, ahead));
    court.finish();
}
