//! The commits one head has and another commit does not, and the identity of
//! each change they made.
use super::*;

fn only_base(
    court: &Court,
    request: &ExecutionRequest<'_, '_>,
    target: &ProductBranchObservation,
    source: &ProductBranchObservation,
) -> RetainedMergeBases {
    let bases = court
        .world
        .branch_port()
        .merge_bases(request, target, source, WIDE)
        .unwrap();
    assert_eq!(bases.commits().count(), 1);
    bases
}

/// The range's commits with the commit each continues, newest first.
fn ranged(
    court: &Court,
    request: &ExecutionRequest<'_, '_>,
    head: &ProductBranchObservation,
    bases: &RetainedMergeBases,
) -> Vec<(CompositeCommitIdentity, CompositeCommitIdentity, bool)> {
    let below = bases.commits().next().unwrap();
    let range = court
        .world
        .branch_port()
        .exclusive_range(request, head, below, WIDE)
        .unwrap();
    range
        .commits()
        .iter()
        .map(|one| {
            let (commit, mainline) = (one.commit().identity(), one.mainline().identity());
            (*commit, *mainline, one.is_merge())
        })
        .collect()
}

#[test]
fn a_range_holds_what_one_head_added_and_follows_each_mainline() {
    let funding = crate::test_execution_policy::serial_request();
    let request = ExecutionRequest::serial(&funding);
    let court = Court::compile();
    let root = court.bootstrap();
    let forked = fork(&court, &request, &root, "side");
    let side = publish(&court, &forked, "7");
    let main = publish(&court, &root, "5");
    let merged = merge(&court, &main, &side, "9");
    let ahead = publish(&court, &side, "8");

    let bases = only_base(&court, &request, &merged, &ahead);
    assert_eq!(
        bases.commits().next().unwrap().identity(),
        side.selected_commit()
    );
    assert_eq!(
        ranged(&court, &request, &merged, &bases),
        [
            (*merged.selected_commit(), *main.selected_commit(), true),
            (*main.selected_commit(), *root.selected_commit(), false),
        ],
        "the merged branch's own commits are behind the base"
    );
    assert_eq!(
        ranged(&court, &request, &ahead, &bases),
        [(*ahead.selected_commit(), *side.selected_commit(), false)]
    );
    assert!(matches!(
        court.world.branch_port().exclusive_range(
            &request,
            &merged,
            bases.commits().next().unwrap(),
            NonZeroUsize::MIN
        ),
        Err(RuntimeWorldServiceDenial::Denied(
            CompositeMergeBaseDenial::WalkBudgetExhausted
        ))
    ));
    drop(bases);
    close(&court, &request, &[&ahead]);
    drop((root, forked, side, main, merged, ahead));
    court.finish();
}

/// One change is one event from whichever head it is read, and no two changes
/// share one.
#[test]
fn an_event_is_named_by_its_commit_and_its_place_in_it() {
    let funding = crate::test_execution_policy::serial_request();
    let request = ExecutionRequest::serial(&funding);
    let court = Court::compile();
    let root = court.bootstrap();
    let side = publish(&court, &fork(&court, &request, &root, "side"), "7");
    let left = publish(&court, &fork(&court, &request, &side, "left"), "8");
    let right = publish(&court, &fork(&court, &request, &side, "right"), "8");
    let events = |head: &ProductBranchObservation| {
        let bases = only_base(&court, &request, head, &root);
        let below = bases.commits().next().unwrap();
        let range = court
            .world
            .branch_port()
            .exclusive_range(&request, head, below, WIDE)
            .unwrap();
        let events: Vec<_> = range
            .commits()
            .iter()
            .flat_map(|commit| [commit.event(0), commit.event(1)])
            .collect();
        events
    };
    let (left_events, right_events) = (events(&left), events(&right));
    let shared: Vec<_> = left_events
        .iter()
        .filter(|event| right_events.contains(event))
        .collect();
    assert_eq!(left_events.len(), right_events.len());
    assert!(!shared.is_empty() && shared.len() < left_events.len());
    assert!(shared
        .iter()
        .all(|event| event.origin_commit.ordinal() <= side.selected_commit().ordinal()));
    let distinct: std::collections::BTreeSet<_> = left_events.iter().chain(&right_events).collect();
    assert_eq!(distinct.len(), 2 * left_events.len() - shared.len());
    close(&court, &request, &[&side, &left, &right]);
    drop((root, side, left, right));
    court.finish();
}

/// Retirement folds what it removes into the commit that stays, and hands the
/// root to it. Neither hides a base or a change.
#[test]
fn a_range_survives_retirement_behind_it_and_within_it() {
    let funding = crate::test_execution_policy::serial_request();
    let request = ExecutionRequest::serial(&funding);
    let court = Court::compile();
    let root = court.bootstrap();
    let forked_at = publish(&court, &root, "5");
    let side = publish(&court, &fork(&court, &request, &forked_at, "side"), "7");
    let mut main = publish(&court, &forked_at, "6");
    for amount in ["8", "9", "10"] {
        main = publish(&court, &main, amount);
    }
    let old_root = *root.selected_commit();
    drop(root);
    let retired = court
        .world
        .recovery_port()
        .retire_unprotected_history_with_request(main.selected_commit(), &request)
        .unwrap();
    assert!(retired.contains(&old_root), "{retired:?}");
    let bases = only_base(&court, &request, &main, &side);
    assert_eq!(
        bases.commits().next().unwrap().identity(),
        forked_at.selected_commit()
    );
    assert_eq!(
        ranged(&court, &request, &main, &bases),
        [(*main.selected_commit(), *forked_at.selected_commit(), false)],
        "one commit accounts for every change since the base"
    );
    drop(bases);
    close(&court, &request, &[&side]);
    drop((forked_at, side, main));
    court.finish();
}

/// A merge authors no change, so its mainline's changes stay their own commit's.
#[test]
fn retirement_keeps_both_parents_of_a_merge() {
    let funding = crate::test_execution_policy::serial_request();
    let request = ExecutionRequest::serial(&funding);
    let court = Court::compile();
    let root = court.bootstrap();
    let base = publish(&court, &root, "4");
    let forked = fork(&court, &request, &base, "side");
    let later = fork(&court, &request, &base, "later");
    let side = publish(&court, &forked, "7");
    let mainline = publish(&court, &base, "5");
    let merged = merge(&court, &mainline, &side, "9");
    let head = publish(&court, &merged, "10");
    let parents = [*mainline.selected_commit(), *side.selected_commit()];
    drop((mainline, merged, forked));
    let recovery = court.world.recovery_port();
    let mut retired = recovery
        .retire_changed_history_with_request(&request)
        .unwrap();
    retired.extend(
        recovery
            .retire_unprotected_history_with_request(head.selected_commit(), &request)
            .unwrap(),
    );
    assert_eq!(recovery.retained_commits(&parents).unwrap(), parents);
    let bases = only_base(&court, &request, &head, &later);
    assert_eq!(
        bases.commits().next().unwrap().identity(),
        base.selected_commit()
    );
    let authored: Vec<_> = ranged(&court, &request, &head, &bases)
        .into_iter()
        .filter_map(|(commit, _, is_merge)| (!is_merge).then_some(commit))
        .collect();
    assert!(parents.iter().all(|parent| authored.contains(parent)));
    drop(bases);
    close(&court, &request, &[&side, &later]);
    drop((root, base, later, side, head));
    court.finish();
}
