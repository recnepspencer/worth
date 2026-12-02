//! Dual control through a conflicted review: resolving, sealing or submitting
//! another principal's conflicted merge review records authorship in the WAL
//! custody ledger. Neither the proposer nor the review author may approve or
//! complete the review, even across a cold Directory close and reopen; only a
//! distinct auditor who authored none of the review lands it.
use bank_server::serving_ledger_protection;
use worth_query_host::facade::branches::{
    BranchDenial, BranchProtectionDenial, BranchRequestKey, CompleteRefused, MergeDenial,
    MergeReviewId, MergeSession, ProposeOutcome, Resolved, ResumedReview,
};
use worth_query_host::facade::product::WorthQueryProductBranch as Branch;
use worth_query_host::facade::WorthQueryUserFacingRefusal;

use super::estate_ledger::*;

const DISTINCT_APPROVER_REQUIRED: &str = "world.branch_protection.distinct_approver_required";

fn key(text: &str) -> BranchRequestKey {
    BranchRequestKey::new(text).unwrap()
}

fn assert_distinct_approver_required(denial: &BranchDenial) {
    assert!(
        matches!(
            denial,
            BranchDenial::Merge(MergeDenial::Protected(
                BranchProtectionDenial::DistinctApproverRequired
            ))
        ),
        "{denial:?}"
    );
    assert_eq!(
        denial.user_summary().code(),
        Some(DISTINCT_APPROVER_REQUIRED)
    );
}

/// Creates a genuine `EstateCaseStatusField` conflict (`PendingOpening` -> `Open`
/// on `draft` vs `Released` on `main`), installs dual-control protection on `main`,
/// and has `TELLER` propose the conflicted merge.
fn conflicted_estate_proposal(ledger: &EstateLedger) -> (Branch, MergeReviewId) {
    let draft = ledger.cut("estate-draft");
    ledger.open_conflict_case("open-on-draft", Some(draft));
    ledger.open_conflict_case("open-on-main", None);
    ledger.release_conflict_case("release-on-main", None);

    let supervisor = ledger.principal(SUPERVISOR);
    let session = ledger.bank.branch_session(&supervisor).unwrap();
    let main = session.branch();
    session
        .branches()
        .set_protection(main, serving_ledger_protection())
        .expect("an auditor installs dual-control protection");
    drop(session);

    let teller = ledger.principal(TELLER);
    let session = ledger.bank.branch_session(&teller).unwrap();
    let at = session.branches().observe(main).unwrap().revision();
    let ProposeOutcome::Conflicted(review) = session
        .branches()
        .propose_merge(main, at, draft, key("estate-conflict"))
        .expect("teller proposes conflicted merge")
    else {
        panic!("concurrent Open vs Released status must conflict");
    };
    (main, review.id())
}

/// `who` resumes `review`, resolves every field conflict taking source, and seals it.
fn resolved_and_sealed_by(
    ledger: &EstateLedger,
    who: usize,
    review: MergeReviewId,
) -> MergeSession<bank_domain::schema::BankSchema, Resolved> {
    let actor = ledger.principal(who);
    let session = ledger.bank.branch_session(&actor).unwrap();
    let ResumedReview::Open(mut open) = session
        .branches()
        .resume_review(review)
        .expect("review is open")
    else {
        panic!("expected open conflicted review");
    };
    let mut resolved_count = 0;
    while let Some(conflict) = open.next_unresolved(&session).unwrap() {
        assert_eq!(conflict.conflict().subject().code(), "field");
        open.resolve_field(&session, conflict.take_source().unwrap())
            .expect("field conflict resolves");
        resolved_count += 1;
    }
    assert!(resolved_count >= 1, "at least one field conflict resolved");
    open.seal(&session).map_err(|(_, denial)| denial).unwrap()
}

#[test]
fn a_review_author_cannot_complete_another_principals_conflicted_review_alone() {
    on_each_medium("conflicted-complete-alone", |ledger| {
        let (main, review) = conflicted_estate_proposal(&ledger);
        let sealed = resolved_and_sealed_by(&ledger, SUPERVISOR, review);
        let supervisor = ledger.principal(SUPERVISOR);
        let session = ledger.bank.branch_session(&supervisor).unwrap();
        let at = session.branches().observe(main).unwrap().revision();
        let Err(CompleteRefused::NotSettled(proposal, denial)) =
            sealed.complete(&session, at, key("resolver-complete"))
        else {
            panic!("review author completing alone must be refused");
        };
        assert_distinct_approver_required(&denial);
        assert_eq!(session.branches().observe(main).unwrap().revision(), at);
        drop(session);

        // A distinct supervisor who neither proposed nor resolved lands it.
        let second = ledger.principal(SECOND_SUPERVISOR);
        let session = ledger.bank.branch_session(&second).unwrap();
        let digest = session
            .branches()
            .review_packet(proposal.id())
            .unwrap()
            .digest();
        let approved = session
            .branches()
            .approve_merge(main, &proposal, digest, at, key("third-approves"))
            .expect("distinct supervisor approves");
        assert!(approved.settled_revision() > at);
    });
}

#[test]
fn a_review_author_who_resolves_seals_and_submits_is_refused_approval_across_reopen() {
    on_each_medium("conflicted-submit-reopen", |ledger| {
        let (main, review) = conflicted_estate_proposal(&ledger);
        let sealed = resolved_and_sealed_by(&ledger, SUPERVISOR, review);
        let supervisor = ledger.principal(SUPERVISOR);
        let session = ledger.bank.branch_session(&supervisor).unwrap();
        let at = session.branches().observe(main).unwrap().revision();
        let proposal = sealed
            .submit_proposal(&session)
            .map_err(|(_, denial)| denial)
            .expect("review author submits sealed proposal");
        let digest = session
            .branches()
            .review_packet(proposal.id())
            .unwrap()
            .digest();
        let refused = session
            .branches()
            .approve_merge(main, &proposal, digest, at, key("author-before-reopen"))
            .unwrap_err();
        assert_distinct_approver_required(&refused);
        assert_eq!(session.branches().observe(main).unwrap().revision(), at);
        drop(session);

        // Cold Directory close & reopen must preserve every review author in WAL v4.
        let ledger = ledger.reopened();
        let supervisor = ledger.principal(SUPERVISOR);
        let session = ledger.bank.branch_session(&supervisor).unwrap();
        let main = session.branch();
        let ResumedReview::Proposed(proposal) = session
            .branches()
            .resume_review(review)
            .expect("submitted review survives reopen")
        else {
            panic!("expected proposed review after reopen");
        };
        let refused_after = session
            .branches()
            .approve_merge(main, &proposal, digest, at, key("author-after-reopen"))
            .unwrap_err();
        assert_distinct_approver_required(&refused_after);
        assert_eq!(session.branches().observe(main).unwrap().revision(), at);
        drop(session);

        // A genuinely distinct supervisor approves and settles cleanly.
        let second = ledger.principal(SECOND_SUPERVISOR);
        let session = ledger.bank.branch_session(&second).unwrap();
        let approved = session
            .branches()
            .approve_merge(main, &proposal, digest, at, key("distinct-after-reopen"))
            .expect("distinct supervisor settles reopened proposal");
        assert!(approved.settled_revision() > at);
    });
}
