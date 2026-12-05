//! The edge of history a pick or a revert names: whose events it carries, what
//! keeps it, and how a head stands to it.
use super::*;
use worth_runtime_world_history_dag::facade::CommitParentEdge;

fn patched(
    court: &Court,
    target: &ProductBranchObservation,
    commit: &ProductBranchObservation,
    direction: PatchDirection,
    amount: &str,
) -> ProductBranchObservation {
    let edge = CommitParentEdge::Mainline;
    let using = target.clone().using_patch(commit.clone(), edge, direction);
    publish(court, &using.unwrap(), amount)
}

/// The commits whose events `head` has since it and `other` parted.
fn origins(
    court: &Court,
    request: &ExecutionRequest<'_, '_>,
    head: &ProductBranchObservation,
    other: &ProductBranchObservation,
) -> Vec<CompositeCommitIdentity> {
    let port = court.world.branch_port();
    let bases = port.merge_bases(request, head, other).unwrap();
    let below = bases.commits().next().unwrap();
    let range = port.exclusive_range(request, head, below, WIDE).unwrap();
    let origins = range.origins().iter();
    origins.map(|one| *one.commit().identity()).collect()
}

fn standing(
    court: &Court,
    request: &ExecutionRequest<'_, '_>,
    target: &ProductBranchObservation,
    commit: &ProductBranchObservation,
) -> PatchStanding {
    let port = court.world.branch_port();
    let patch = port.directed_patch(request, commit, None, WIDE).unwrap();
    let edge = (commit, patch.parent());
    let report = port.patch_standing(request, target, edge, WIDE).unwrap();
    report.standing()
}

#[test]
fn a_pick_carries_the_events_of_its_commit_and_a_revert_authors_its_own() {
    let funding = crate::test_execution_policy::serial_request();
    let request = ExecutionRequest::serial(&funding);
    let court = Court::compile();
    let root = court.bootstrap();
    let forked = fork(&court, &request, &root, "side");
    let side = publish(&court, &forked, "7");
    let picked = patched(&court, &root, &side, PatchDirection::Forward, "8");
    assert_eq!(
        picked.commit_generation(),
        1,
        "a picked commit is no parent"
    );
    assert_eq!(
        parents(&court, &picked),
        (Some(*root.selected_commit()), None)
    );
    let fork_of_it = fork(&court, &request, &picked, "later");
    let again = patched(&court, &fork_of_it, &picked, PatchDirection::Forward, "9");
    let reverted = patched(&court, &picked, &picked, PatchDirection::Compensate, "5");
    assert_eq!(
        origins(&court, &request, &picked, &side),
        [*side.selected_commit()]
    );
    let named = {
        let port = court.world.branch_port();
        let bases = port.merge_bases(&request, &picked, &side).unwrap();
        let below = bases.commits().next().unwrap();
        let range = port
            .exclusive_range(&request, &picked, below, WIDE)
            .unwrap();
        let patch = range.commits()[0].patch().expect("a pick names its patch");
        (patch.commit, patch.parent_edge, patch.direction)
    };
    assert_eq!(
        named,
        (
            *side.selected_commit(),
            CommitParentEdge::Mainline,
            PatchDirection::Forward
        )
    );
    assert_eq!(
        origins(&court, &request, &side, &picked),
        [*side.selected_commit()],
        "the event has one identity on both branches, and the fork has none"
    );
    assert!(
        !origins(&court, &request, &again, &picked).contains(side.selected_commit()),
        "a pick of what its base holds adds no event"
    );
    assert_eq!(
        origins(&court, &request, &reverted, &side),
        [*side.selected_commit(), *reverted.selected_commit()]
    );
    for (target, expected) in [
        (&root, PatchStanding::Absent),
        (&picked, PatchStanding::Active),
        (&again, PatchStanding::Active),
        (&reverted, PatchStanding::Compensated),
    ] {
        assert_eq!(standing(&court, &request, target, &side), expected);
    }
    assert_eq!(
        standing(&court, &request, &side, &side),
        PatchStanding::Active
    );
    close(&court, &request, &[&side, &again]);
    drop((root, forked, side, picked, fork_of_it, again, reverted));
    court.finish();
}

/// A branch that merges back what was picked from it holds the event once, and the
/// next merge finds nothing of it to add.
#[test]
fn an_event_a_base_holds_through_a_pick_is_not_added_again() {
    let funding = crate::test_execution_policy::serial_request();
    let request = ExecutionRequest::serial(&funding);
    let court = Court::compile();
    let root = court.bootstrap();
    let forked = fork(&court, &request, &root, "side");
    let side = publish(&court, &forked, "7");
    let picked = patched(&court, &root, &side, PatchDirection::Forward, "8");
    let merged = merge(&court, &side, &picked, "8");
    let ahead = publish(&court, &merged, "9");
    let added = origins(&court, &request, &ahead, &picked);
    assert!(added.contains(ahead.selected_commit()));
    assert!(
        !added.contains(side.selected_commit()),
        "the base has it already: {added:?}"
    );
    close(&court, &request, &[&ahead]);
    drop((root, forked, side, picked, merged, ahead));
    court.finish();
}

/// A patch is exactly the edge its commit recorded.
#[test]
fn a_commit_another_was_folded_into_has_no_patch() {
    let funding = crate::test_execution_policy::serial_request();
    let request = ExecutionRequest::serial(&funding);
    let court = Court::compile();
    let root = court.bootstrap();
    let mut head = publish(&court, &root, "5");
    for amount in ["6", "7"] {
        head = publish(&court, &head, amount);
    }
    let port = court.world.branch_port();
    assert!(port.directed_patch(&request, &head, None, WIDE).is_ok());
    drop(root);
    let retired = court
        .world
        .recovery_port()
        .retire_unprotected_history_with_request(head.selected_commit(), &request)
        .unwrap();
    assert!(!retired.is_empty());
    let denied = port.directed_patch(&request, &head, None, WIDE);
    assert!(
        matches!(
            denied,
            Err(RuntimeWorldServiceDenial::Denied(
                DirectedPatchDenial::Ancestry(CompositeMergeBaseDenial::HistoryUnavailable)
            ))
        ),
        "{denied:?}"
    );
    drop(head);
    court.finish();
}

/// A pick needs both ends of its edge for as long as it is kept, or the event it
/// carries would be folded into another commit's.
#[test]
fn retirement_keeps_both_ends_of_a_used_edge_and_the_commits_that_use_it() {
    let funding = crate::test_execution_policy::serial_request();
    let request = ExecutionRequest::serial(&funding);
    let court = Court::compile();
    let root = court.bootstrap();
    let forked = fork(&court, &request, &root, "side");
    let parent = publish(&court, &publish(&court, &forked, "4"), "7");
    let commit = publish(&court, &parent, "8");
    let side = publish(&court, &publish(&court, &commit, "9"), "10");
    let mainline = publish(&court, &publish(&court, &root, "3"), "5");
    let picked = patched(&court, &mainline, &commit, PatchDirection::Forward, "6");
    let between = publish(&court, &picked, "11");
    let reverted = patched(&court, &between, &picked, PatchDirection::Compensate, "5");
    let head = publish(&court, &publish(&court, &reverted, "12"), "13");
    let needed: Vec<_> = [&parent, &commit, &mainline, &picked, &between, &reverted]
        .into_iter()
        .map(|observed| *observed.selected_commit())
        .collect();
    drop((parent, commit, mainline, picked, between, reverted));
    let recovery = court.world.recovery_port();
    let mut retired = recovery
        .retire_changed_history_with_request(&request)
        .unwrap();
    for kept in [&head, &side] {
        let kept = kept.selected_commit();
        let behind = recovery.retire_unprotected_history_with_request(kept, &request);
        retired.extend(behind.unwrap());
    }
    assert!(!retired.is_empty(), "what nothing names is retired");
    assert_eq!(recovery.retained_commits(&needed).unwrap(), needed);
    assert!(origins(&court, &request, &head, &side).contains(&needed[1]));

    close(&court, &request, &[&side]);
    let kept = recovery.retained_commits(&needed).unwrap();
    assert_eq!(kept, needed, "a closed branch's edge is still used");
    drop((root, forked, side, head));
    court.finish();
}

#[test]
fn a_patch_of_another_world_is_not_used() {
    let court = Court::compile();
    let root = court.bootstrap();
    let other = Court::compile();
    let foreign = other.bootstrap();
    let used = root.clone().using_patch(
        foreign.clone(),
        CommitParentEdge::Mainline,
        PatchDirection::Forward,
    );
    assert_eq!(used.unwrap_err(), ProductBranchMergeDenial::ForeignOwner);
    drop((root, foreign));
    court.finish();
    other.finish();
}
