//! What a decision's record means once its process, or its authority, is gone.
use super::*;
use worth_proof::{
    InstalledReferenceMoveOwner, ReferenceMoveAbilities, ReferenceMoveDecision, ReferenceMoveKind,
};

const APPROVER: ReferenceMoveAbilities = ReferenceMoveAbilities {
    merge: true,
    bound_review: false,
    administer: true,
    distinct_approver: false,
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
    let decides = InstalledReferenceMoveOwner::fresh();
    let branches = f.world.branch_port();
    assert!(branches.install_reference_move_authority(decides.authority()));
    let decide = |target: &ProductBranchObservation, authority: &_, kind| {
        let scope = branches
            .reference_move_scope(target, authority, kind)
            .unwrap();
        assert_eq!(scope.home_incarnation, 1);
        decides.admit_move(ReferenceMoveDecision {
            scope,
            draft_digest: [4; 32],
            principal: [6; 32],
            abilities: APPROVER,
        })
    };
    let rules = BranchProtection::protected()
        .forbid_direct_writes()
        .forbid_delete();
    let administered = decide(&main, &main, ReferenceMoveKind::Administer);
    let administered = branches
        .admit_reference_move(main.clone(), &administered)
        .unwrap();
    let state = branches
        .set_branch_protection(&request, &administered, rules)
        .unwrap();
    assert_eq!(state.epoch, 1);
    let merging = decide(&main, &main, ReferenceMoveKind::Merge);
    let merging = branches
        .admit_reference_move(main.merging(side.clone()).unwrap(), &merging)
        .unwrap();
    performed(publish(&f, &request, merging, "merged"));
    let main = head(&f);
    let merged = described(&f, &request);
    assert!(merged.3.is_some(), "a protected merge was recorded");
    let successor = sibling(&f, &request, &main, "revoked-grants");
    // The serving successor carries the updated authorization data.
    performed(publish(&f, &request, successor.clone(), "revocation"));
    let successor = f
        .world
        .observation_port()
        .observe_product_branch(successor.branch_identity())
        .unwrap();
    let old_authority = decide(&side, &main, ReferenceMoveKind::Administer);
    branches
        .admit_reference_move(side.clone(), &old_authority)
        .unwrap();
    let forward = decide(&main, &main, ReferenceMoveKind::FastForward);
    let forward = branches
        .admit_reference_move(main.clone(), &forward)
        .unwrap();
    branches
        .adopt_product_root(&request, &forward, &successor)
        .unwrap();
    assert_eq!(
        f.world
            .observation_port()
            .observe_product_branch(main.branch_identity())
            .unwrap(),
        main
    );
    assert!(matches!(
        branches.admit_reference_move(side.clone(), &old_authority),
        Err(RuntimeWorldReferenceDenial::Protection(
            Denial::StaleAuthority
        ))
    ));
    let selected = described(&f, &request);
    let occurrence = successor.lifecycle_incarnation();
    drop((forward, administered, main, side, successor));

    let f = f.reopen(&request);
    assert_eq!(
        described(&f, &request),
        selected,
        "the root advance is replayed"
    );
    let branches = f.world.branch_port();
    let main = head(&f);
    assert_eq!(main.lifecycle_incarnation().ordinal(), occurrence.ordinal());
    let replayed = branches
        .branch_protection(main.lifecycle_incarnation())
        .unwrap();
    assert_eq!((replayed.rules, replayed.epoch), (rules, 2));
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
    let scope = branches
        .reference_move_scope(&main, &main, ReferenceMoveKind::Administer)
        .unwrap();
    let decided = fresh.admit_move(ReferenceMoveDecision {
        scope,
        draft_digest: [4; 32],
        principal: [6; 32],
        abilities: APPROVER,
    });
    branches
        .admit_reference_move(main.clone(), &decided)
        .expect("the replayed root is authoritative");
    drop((refused, main));
    f.finish(&request);
}

/// Who decides for the fixture's World, and what it may decide.
fn governed(f: &Fixture) -> InstalledReferenceMoveOwner {
    let decides = InstalledReferenceMoveOwner::fresh();
    assert!(f
        .world
        .branch_port()
        .install_reference_move_authority(decides.authority()));
    decides
}

fn decided(
    f: &Fixture,
    decides: &InstalledReferenceMoveOwner,
    target: &ProductBranchObservation,
    authority: &ProductBranchObservation,
    kind: ReferenceMoveKind,
) -> Result<ProductBranchObservation, RuntimeWorldReferenceDenial> {
    let branches = f.world.branch_port();
    let scope = branches
        .reference_move_scope(target, authority, kind)
        .unwrap();
    branches.admit_reference_move(
        target.clone(),
        &decides.admit_move(ReferenceMoveDecision {
            scope,
            draft_digest: [4; 32],
            principal: [6; 32],
            abilities: APPROVER,
        }),
    )
}

/// A change of policy whose fate is unknown bars its branch, so nothing ends or
/// repeats it before reopening says whether it landed.
#[test]
fn an_unresolved_policy_change_bars_its_branch_until_reopening_replays_it() {
    for landed in [true, false] {
        let funding = crate::test_execution_policy::serial_request();
        let request = ExecutionRequest::serial(&funding);
        let mut f = Fixture::journal(&request);
        let main = root(&mut f, &request);
        let side = sibling(&f, &request, &main, "side");
        let decides = governed(&f);
        let rules = BranchProtection::protected().forbid_delete();
        let target = decided(&f, &decides, &side, &main, ReferenceMoveKind::Administer).unwrap();
        let branches = f.world.branch_port();
        f.recorder.undecide_next(landed);
        assert!(matches!(
            branches.set_branch_protection(&request, &target, rules),
            Err(RuntimeWorldReferenceDenial::ReopenRequired)
        ));
        assert!(
            branches
                .retire_product_branch_with_request(&side, &request)
                .is_err(),
            "a branch whose policy is undecided cannot end"
        );
        assert!(branches
            .set_branch_protection(&request, &target, rules)
            .is_err());
        drop((target, main, side));

        let f = f.reopen(&request);
        let installed = f
            .world
            .observation_port()
            .installed_product_branches(&request)
            .unwrap();
        let side = installed
            .branches()
            .iter()
            .find(|branch| branch.branch_identity().name().as_str() == "side")
            .expect("the branch survived");
        let replayed = f
            .world
            .branch_port()
            .branch_protection(side.lifecycle_incarnation())
            .unwrap();
        assert_eq!(replayed.epoch, u64::from(landed));
        assert_eq!(replayed.rules.forbids_delete(), landed);
        f.finish(&request);
    }
}

/// Until reopening says which root serves, neither one authorizes a move.
#[test]
fn a_root_whose_replacement_is_unresolved_authorizes_nothing() {
    let funding = crate::test_execution_policy::serial_request();
    let request = ExecutionRequest::serial(&funding);
    let mut f = Fixture::journal(&request);
    let main = root(&mut f, &request);
    let side = sibling(&f, &request, &main, "side");
    let successor = sibling(&f, &request, &main, "successor");
    let decides = governed(&f);
    let administer = ReferenceMoveKind::Administer;
    decided(&f, &decides, &side, &main, administer).expect("the serving root authorizes");

    let branches = f.world.branch_port();
    f.recorder.refuse_next_publication();
    assert!(branches
        .adopt_product_root(&request, &main, &successor)
        .is_err());
    let admitted = decided(&f, &decides, &side, &main, ReferenceMoveKind::Write)
        .expect("a refused adoption changed nothing");

    f.recorder.undecide_next(true);
    assert!(matches!(
        branches.adopt_product_root(&request, &main, &successor),
        Err(ProductRootAdoptionDenial::RecoveryRequired)
    ));
    let write = f.world.publication_port().open_publication_without_signal(
        &request,
        admitted.clone(),
        f.recorder.program_source(&admitted),
        RelationalTransactionIntent::ordinary(),
        &RuntimeWorldCancellationSource::new().token(),
        None,
    );
    let WorldOpenAttemptOutcome::Refused(WorldOpenAttemptRefusal::Reservation(refused)) = write
    else {
        panic!("a decision made on either root is refused: {write:?}")
    };
    assert!(
        matches!(
            refused.cause(),
            NoEffectCause::BranchProtection(BranchProtectionDenial::StaleAuthority)
        ),
        "{refused:?}"
    );
    let expected = successor.lifecycle_incarnation().ordinal();
    drop((refused, admitted, main, side, successor));

    let f = f.reopen(&request);
    let main = head(&f);
    assert_eq!(main.lifecycle_incarnation().ordinal(), expected);
    let decides = governed(&f);
    decided(&f, &decides, &main, &main, administer).expect("the replayed root authorizes");
    drop(main);
    f.finish(&request);
}
