//! A merge reopens with both parents, keeps its second one through compaction,
//! and recovers from a kill under the decision it was made with.
use super::*;
use std::num::NonZeroUsize;
use worth_proof::{
    InstalledReferenceMoveOwner, ReferenceMoveAbilities, ReferenceMoveDecision, ReferenceMoveKind,
};
use worth_relational::facade::mvcc::RelationalTransactionIntent;

const WIDE: NonZeroUsize = NonZeroUsize::new(1_000).unwrap();

fn head(f: &Fixture) -> ProductBranchObservation {
    f.world
        .observation_port()
        .observe_root_product_branch()
        .unwrap()
}

fn sibling(
    f: &Fixture,
    request: &ExecutionRequest<'_, '_>,
    source: &ProductBranchObservation,
    name: &str,
) -> ProductBranchObservation {
    match create(f, request, source, name, true, false) {
        RuntimeWorldBranchCreationOutcome::Performed(branch) => branch,
        other => panic!("sibling {name}: {other:?}"),
    }
}

/// Publish one entity from `expected`.
fn publish(
    f: &Fixture,
    request: &ExecutionRequest<'_, '_>,
    expected: ProductBranchObservation,
    entity: &str,
) -> WorldDurablePublicationOutcome {
    let cancellation = RuntimeWorldCancellationSource::new();
    let port = f.world.publication_port();
    let opened = match port.open_publication_without_signal(
        request,
        expected.clone(),
        f.recorder.program_source(&expected),
        RelationalTransactionIntent::ordinary(),
        &cancellation.token(),
        None,
    ) {
        WorldOpenAttemptOutcome::Opened(value) => value,
        other => panic!("durable open: {other:?}"),
    };
    let mut transaction = f
        .native
        .begin_branch_transaction(
            expected.basis().relational_basis(),
            RelationalTransactionIntent::ordinary(),
        )
        .unwrap();
    transaction
        .push_batch(
            worth_testkit_relational::durable_publication::batch_create(entity),
            request.allocation_policy(),
        )
        .unwrap();
    let proposal = transaction.validate(request, &f.native).unwrap();
    let prepared = opened.prepare_native(&f.native, request, proposal).unwrap();
    port.execute_durable_without_signal(*request, prepared, &cancellation.token())
}

fn performed(outcome: WorldDurablePublicationOutcome) {
    match outcome {
        WorldDurablePublicationOutcome::Performed(done) => drop(done.consume()),
        other => panic!("durable publication: {other:?}"),
    }
}

/// The head commit's ordinal, generation, and its parents' ordinals.
fn described(
    f: &Fixture,
    request: &ExecutionRequest<'_, '_>,
) -> (u64, u64, Option<u64>, Option<u64>) {
    let head = head(f);
    let traced = f
        .world
        .observation_port()
        .trace_product_branch_ancestry(request, head.lifecycle_incarnation(), NonZeroUsize::new(1))
        .unwrap();
    let commit = traced.commits().next().unwrap();
    (
        commit.identity().ordinal(),
        head.commit_generation(),
        commit
            .parent()
            .mainline()
            .map(CompositeCommitIdentity::ordinal),
        commit
            .parent()
            .merged_source()
            .map(CompositeCommitIdentity::ordinal),
    )
}

/// S5 on a durable Home: closing, compacting, checkpointing and reopening.
#[test]
fn a_merge_reopens_with_both_parents_and_keeps_the_second_through_compaction() {
    let funding = crate::test_execution_policy::serial_request();
    let request = ExecutionRequest::serial(&funding);
    let mut f = Fixture::journal(&request);
    let main = root(&mut f, &request);
    let side = sibling(&f, &request, &main, "side");
    let nested = sibling(&f, &request, &side, "nested");
    performed(publish(&f, &request, main, "before"));
    let main = head(&f);
    let parents = (
        main.selected_commit().ordinal(),
        side.selected_commit().ordinal(),
    );
    performed(publish(
        &f,
        &request,
        main.merging(side.clone()).unwrap(),
        "merged",
    ));
    let merged = described(&f, &request);
    assert_eq!((merged.2, merged.3), (Some(parents.0), Some(parents.1)));
    assert_eq!(merged.1, 2, "one above each parent");
    drop((side, nested));

    let f = f.reopen(&request);
    assert_eq!(
        described(&f, &request),
        merged,
        "the journal keeps both parents"
    );
    let named = |f: &Fixture, name: &str| {
        let installed = f
            .world
            .observation_port()
            .installed_product_branches(&request)
            .unwrap();
        let branch = installed
            .branches()
            .iter()
            .find(|branch| branch.branch_identity().name().as_str() == name)
            .unwrap();
        f.world
            .observation_port()
            .observe_product_branch(branch.branch_identity())
            .unwrap()
    };
    let side = named(&f, "side");
    let source = side.selected_commit().clone();
    let report = f
        .world
        .branch_port()
        .retire_product_branch_with_request(&side, &request)
        .unwrap();
    drop((report, side));
    f.world
        .recovery_port()
        .release_retired_branch_history_with_request(&source, &request)
        .unwrap();
    for entity in ["after-1", "after-2", "after-3"] {
        performed(publish(&f, &request, head(&f), entity));
    }
    f.world
        .recovery_port()
        .retire_changed_history_with_request(&request)
        .unwrap();
    let before = f
        .world
        .recovery_port()
        .retained_commits(&[source.clone()])
        .unwrap();
    assert_eq!(before, [source], "compaction keeps the second parent");

    let f = f.reopen(&request);
    let (nested, newest) = (named(&f, "nested"), head(&f));
    let bases = f
        .world
        .branch_port()
        .merge_bases(&request, &newest, &nested, WIDE)
        .unwrap();
    assert_eq!(
        bases
            .commits()
            .map(|commit| commit.identity().ordinal())
            .collect::<Vec<_>>(),
        [parents.1],
        "and it is still where the two histories meet"
    );
    drop((bases, nested, newest));
    f.finish(&request);
}

/// A merge killed after its data became durable completes as the same merge.
#[test]
fn a_killed_merge_continues_with_both_of_its_parents() {
    let funding = crate::test_execution_policy::serial_request();
    let request = ExecutionRequest::serial(&funding);
    let mut f = Fixture::journal(&request);
    let main = root(&mut f, &request);
    let side = sibling(&f, &request, &main, "side");
    performed(publish(&f, &request, main, "before"));
    let main = head(&f);
    let parents = (
        main.selected_commit().ordinal(),
        side.selected_commit().ordinal(),
    );
    f.recorder.crash_after(1);
    let killed = publish(&f, &request, main.merging(side.clone()).unwrap(), "merged");
    assert!(
        matches!(
            killed,
            WorldDurablePublicationOutcome::RecoveryRequired { .. }
        ),
        "{killed:?}"
    );
    drop((killed, side));

    let f = f.reopen(&request);
    assert_eq!(
        described(&f, &request).0,
        parents.0,
        "the head has not moved"
    );
    continue_recovered(&f, &request);
    let merged = described(&f, &request);
    assert_eq!((merged.2, merged.3), (Some(parents.0), Some(parents.1)));
    let f = f.reopen(&request);
    assert_eq!(described(&f, &request), merged);
    f.finish(&request);
}

/// Continue the one recovered original to its occurrence.
fn continue_recovered(f: &Fixture, request: &ExecutionRequest<'_, '_>) {
    let recovery = f.world.recovery_port();
    let page = f.world.inspection_port().recovery_page(None, WIDE).unwrap();
    let [row] = page.rows() else {
        panic!("one recovered original")
    };
    let effects = recovery.inspect_recovered_effects(row.handle()).unwrap();
    let mut outcome = recovery.continue_recovered_effects(request, effects);
    while let WorldRecoveredContinuationOutcome::Pending(effects) = outcome {
        outcome = recovery.continue_recovered_effects(request, effects);
    }
    assert!(
        matches!(outcome, WorldRecoveredContinuationOutcome::Published { .. }),
        "{outcome:?}"
    );
}

const APPROVER: ReferenceMoveAbilities = ReferenceMoveAbilities {
    merge: true,
    bound_review: false,
    administer: true,
};

/// A protected merge was decided, recorded and then its approver was revoked.
/// Reopening replays what was recorded and asks no one; a new move is asked.
#[test]
fn recorded_decisions_replay_after_their_authority_is_gone() {
    use BranchProtectionDenial as Denial;
    let funding = crate::test_execution_policy::serial_request();
    let request = ExecutionRequest::serial(&funding);
    let mut f = Fixture::journal(&request);
    let main = root(&mut f, &request);
    let side = sibling(&f, &request, &main, "side");
    let grants = sibling(&f, &request, &main, "grants");
    let decides = InstalledReferenceMoveOwner::fresh();
    let branches = f.world.branch_port();
    assert!(branches.install_reference_move_authority(decides.authority()));
    let decide = |target: ProductBranchObservation, authority: &_, kind| {
        let scope = branches
            .reference_move_scope(&target, authority, kind)
            .unwrap();
        assert_eq!(scope.home_incarnation, 1);
        let decided = decides.admit_move(ReferenceMoveDecision {
            scope,
            draft_digest: [4; 32],
            principal: [6; 32],
            abilities: APPROVER,
        });
        branches.admit_reference_move(target, &decided).unwrap()
    };
    let rules = BranchProtection::protected()
        .forbid_direct_writes()
        .forbid_delete();
    let administered = decide(main.clone(), &grants, ReferenceMoveKind::Administer);
    let state = branches
        .set_branch_protection(&request, &administered, rules)
        .unwrap();
    assert_eq!(state.epoch, 1);
    let merging = decide(
        main.clone().merging(side.clone()).unwrap(),
        &grants,
        ReferenceMoveKind::Merge,
    );
    performed(publish(&f, &request, merging, "merged"));
    let merged = described(&f, &request);
    // The authority is revoked: its branch moves, then ends.
    let occurrence = main.lifecycle_incarnation();
    let ended = branches
        .retire_product_branch_with_request(&grants, &request)
        .unwrap();
    drop((ended, administered, main, side, grants));

    let f = f.reopen(&request);
    assert_eq!(
        described(&f, &request),
        merged,
        "the merge is not judged again"
    );
    let branches = f.world.branch_port();
    let main = head(&f);
    assert_eq!(main.lifecycle_incarnation().ordinal(), occurrence.ordinal());
    let replayed = branches
        .branch_protection(main.lifecycle_incarnation())
        .unwrap();
    assert_eq!((replayed.rules, replayed.epoch), (rules, 1));
    let write = f.world.publication_port().open_publication_without_signal(
        &request,
        main.clone(),
        f.recorder.program_source(&main),
        RelationalTransactionIntent::ordinary(),
        &RuntimeWorldCancellationSource::new().token(),
        None,
    );
    let WorldOpenAttemptOutcome::Refused(WorldOpenAttemptRefusal::Reservation(refused)) = write
    else {
        panic!("a new write is judged: {write:?}")
    };
    assert!(matches!(
        refused.cause(),
        NoEffectCause::BranchProtection(Denial::DirectWriteForbidden)
    ));
    let fresh = InstalledReferenceMoveOwner::fresh();
    assert!(branches.install_reference_move_authority(fresh.authority()));
    let stale = decides.admit_move(ReferenceMoveDecision {
        scope: branches
            .reference_move_scope(&main, &main, ReferenceMoveKind::Administer)
            .unwrap(),
        draft_digest: [4; 32],
        principal: [6; 32],
        abilities: APPROVER,
    });
    assert!(
        matches!(
            branches.admit_reference_move(main.clone(), &stale),
            Err(RuntimeWorldReferenceDenial::Protection(
                Denial::UnrecognizedAuthority
            ))
        ),
        "a decision of an earlier process authorizes nothing"
    );
    drop((refused, main));
    f.finish(&request);
}
