//! The protection gate refuses a step on a journaled Home before anything is
//! journaled or moved, and the recorded rules refuse it again after reopen.
use super::*;
use worth_proof::{
    InstalledReferenceMoveOwner, ReferenceMoveAbilities, ReferenceMoveDecision, ReferenceMoveKind,
};

fn protect(f: &Fixture, request: &ExecutionRequest<'_, '_>, target: &ProductBranchObservation) {
    let decides = InstalledReferenceMoveOwner::fresh();
    let port = f.world.branch_port();
    assert!(port.install_reference_move_authority(decides.authority()));
    let scope = port
        .reference_move_scope(target, target, ReferenceMoveKind::Administer)
        .unwrap();
    let decided = decides.admit_move(ReferenceMoveDecision {
        scope,
        draft_digest: [4; 32],
        principal: [6; 32],
        abilities: ReferenceMoveAbilities {
            merge: false,
            bound_review: false,
            administer: true,
            distinct_approver: false,
        },
    });
    let target = port.admit_reference_move(target.clone(), &decided).unwrap();
    let rules = BranchProtection::protected().share_workspace();
    let state = port.set_branch_protection(request, &target, rules).unwrap();
    assert_eq!(state.rules, rules);
}

#[test]
fn a_shared_reference_refuses_a_step_before_and_after_reopen() {
    let funding = crate::test_execution_policy::serial_request();
    let request = ExecutionRequest::serial(&funding);
    let mut f = Fixture::journal(&request);
    let commits = three_commits(&mut f, &request);
    protect(&f, &request, &head(&f));
    let protected = head(&f);
    let rows = f.recorder.row_count();
    assert!(matches!(
        step_to(&f, &request, &protected, commits[2]),
        Err(ProductBranchNavigationDenial::Protection(
            BranchProtectionDenial::NavigationForbidden
        ))
    ));
    assert_eq!(f.recorder.row_count(), rows, "nothing was journaled");
    owners_agree(&f, &protected);
    drop(protected);

    let f = f.reopen(&request);
    let reopened = head(&f);
    assert!(matches!(
        step_to(&f, &request, &reopened, commits[2]),
        Err(ProductBranchNavigationDenial::Protection(
            BranchProtectionDenial::NavigationForbidden
        ))
    ));
    owners_agree(&f, &reopened);
    drop(reopened);
    f.finish(&request);
}
