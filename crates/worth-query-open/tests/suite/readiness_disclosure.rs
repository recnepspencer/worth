//! Readiness tells a requester without `ReadSensitive` nothing about an
//! approver it may not see: whether such an approver approved an older
//! plan, was deactivated or lost its rights since approving, the
//! requester observes the readiness it would had nobody approved. An
//! auditor who may see approvers is told each discard.

use worth_query_host::{ApprovalProposal, ApprovalReadiness, BranchId, GrantTarget, MAIN};

use super::merge_review_rights::{desks, feature, file, Desks};

/// What a hidden approver may do in one world, given the feature and the
/// plan's digest.
type Hidden = fn(&Desks, BranchId, ApprovalProposal);

/// Readiness of the feature's merge into main for Alice and for the
/// auditor, after `hidden`.
fn readiness_after(hidden: Hidden) -> (ApprovalReadiness, ApprovalReadiness) {
    let desks = desks();
    let source = feature(&desks.alice, "feature", &["printer jam"]);
    let preview = desks
        .alice
        .branches()
        .review(worth_query_host::ReviewTarget::Merge(source));
    hidden(&desks, source, preview.unwrap().proposal().unwrap().clone());
    let of = |session: &worth_query_host::Session<_>| {
        let review = session
            .branches()
            .review(worth_query_host::ReviewTarget::Merge(source));
        review.unwrap().readiness().unwrap().clone()
    };
    (of(&desks.alice), of(&desks.auditor))
}

fn moves_the_plan(desks: &Desks, source: BranchId) {
    desks.alice.branches().switch(source).unwrap();
    file(
        &desks.alice,
        worth_query_decl::ScopeKey::DEFAULT,
        "toner low",
    );
    desks.alice.branches().switch(MAIN).unwrap();
}

#[test]
fn a_hidden_approvers_discarded_approval_is_unobservable_without_read_sensitive() {
    let nobody: Hidden = |_, _, _| {};
    let deactivated: Hidden = |desks, _source, digest| {
        desks.bob.branches().approve(&digest).unwrap();
        let bob = desks.bob.principal();
        worth_query_ops::OpsHome::new(&desks.home)
            .governance()
            .deactivate_principal(bob)
            .unwrap();
    };
    let revoked: Hidden = |desks, _source, digest| {
        desks.bob.branches().approve(&digest).unwrap();
        let bob_at_main = worth_query_host::grant_named(b"bob@main");
        desks
            .home
            .govern(|tx| tx.revoke(GrantTarget::Branch(MAIN), bob_at_main))
            .unwrap();
    };
    let (unapproved, told) = readiness_after(nobody);
    for hidden in [deactivated, revoked] {
        let (alice, auditor) = readiness_after(hidden);
        assert_eq!(alice, unapproved);
        assert_ne!(auditor, told, "the auditor is told of Bob's approval");
    }

    let moved: Hidden = |desks, source, _| moves_the_plan(desks, source);
    let older: Hidden = |desks, source, digest| {
        desks.bob.branches().approve(&digest).unwrap();
        moves_the_plan(desks, source);
    };
    let ((unapproved, told), (alice, auditor)) = (readiness_after(moved), readiness_after(older));
    assert_eq!(alice, unapproved);
    assert_ne!(auditor, told, "the auditor is told of Bob's older approval");
}
