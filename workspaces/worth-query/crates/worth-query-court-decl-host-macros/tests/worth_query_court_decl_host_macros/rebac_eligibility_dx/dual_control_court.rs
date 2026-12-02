//! Dual control: a branch whose protection requires a distinct approver takes no
//! merge approved by a principal that authored its review, however many
//! abilities it holds: not its proposer, nor whoever resolved its conflicts,
//! sealed or submitted it. It takes the same proposal once a principal that
//! authored none of it approves.
use worth_query_host::facade::audit::BranchAuditOperation;
use worth_query_host::facade::branches::{
    BranchDenial, BranchProtection, BranchProtectionDenial, BranchRequestKey, CompleteRefused,
    MergeDenial, MergeReviewId, MergeSession, ProposeOutcome, Resolved, ResumedReview,
};
use worth_query_host::facade::product::WorthQueryProductBranch;
use worth_query_host::facade::WorthQueryUserFacingRefusal;

use super::branch_catalog_court::cut;
use super::forked_home::{on_each_medium, ForkedHome};
use super::*;

const DISTINCT_APPROVER_REQUIRED: &str = "world.branch_protection.distinct_approver_required";

fn key(text: &str) -> BranchRequestKey {
    BranchRequestKey::new(text).unwrap()
}

fn dual_control() -> BranchProtection {
    BranchProtection::protected()
        .forbid_direct_writes()
        .require_bound_review_packet()
        .require_distinct_approver()
}

/// The refusal dual control gives, with its own stable code.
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
    let summary = denial.user_summary();
    assert_eq!(summary.code(), Some(DISTINCT_APPROVER_REQUIRED));
}

/// Under dual control, jade, who may read branches but not merge, proposes a
/// merge whose roles conflict. Answers the serving branch and the open review.
fn conflicted_by_reader(world: &ForkedHome) -> (WorthQueryProductBranch, MergeReviewId) {
    // Both sides assign before the serving branch forbids direct writes.
    let draft = cut(world, "draft").branch();
    let on_draft = world.session("admin").on_branch(draft);
    assign(&on_draft, "carol-on-d2", 4, "approver", "D2");
    let admin = world.session("admin");
    assign(&admin, "carol-on-d2", 4, "reader", "D2");
    let main = admin.branch();
    admin
        .branches()
        .set_protection(main, dual_control())
        .unwrap();
    drop((admin, on_draft));
    let jade = world.session("jade");
    let at = jade.branches().observe(main).unwrap().revision();
    let ProposeOutcome::Conflicted(session) = jade
        .branches()
        .propose_merge(main, at, draft, key("roles"))
        .unwrap()
    else {
        panic!("the roles conflict");
    };
    (main, session.id())
}

/// `subject` resumes another principal's open review, resolves every conflict
/// and seals it.
fn sealed_by(
    world: &ForkedHome,
    subject: &str,
    review: MergeReviewId,
) -> MergeSession<QmsSchema, Resolved> {
    let agent = world.session(subject);
    let ResumedReview::Open(mut session) = agent.branches().resume_review(review).unwrap() else {
        panic!("the review is open");
    };
    while let Some(conflict) = session.next_unresolved(&agent).unwrap() {
        session
            .resolve_field(&agent, conflict.take_source().unwrap())
            .unwrap();
    }
    session.seal(&agent).map_err(|(_, denial)| denial).unwrap()
}

#[test]
fn a_proposer_cannot_approve_its_own_merge_and_another_approver_lands_it() {
    on_each_medium("dual-control", |world| {
        let admin = world.session("admin");
        let main = admin.branch();
        admin
            .branches()
            .set_protection(main, dual_control())
            .unwrap();
        drop(admin);
        let draft = cut(&world, "draft").branch();
        assign(
            &world.session("admin").on_branch(draft),
            "carol-on-d3",
            4,
            "approver",
            "D3",
        );
        // Hugo may read branches and merge: both abilities, one principal.
        let hugo = world.session("hugo");
        let at = hugo.branches().observe(main).unwrap().revision();
        let ProposeOutcome::Proposed(proposal) = hugo
            .branches()
            .propose_merge(main, at, draft, key("d3"))
            .unwrap()
        else {
            panic!("the proposal is clean");
        };
        let reviewed = hugo
            .branches()
            .review_packet(proposal.id())
            .unwrap()
            .digest();
        let refused = hugo
            .branches()
            .approve_merge(main, &proposal, reviewed, at, key("hugo"))
            .unwrap_err();
        assert_distinct_approver_required(&refused);
        let summary = refused.user_summary();
        let code = summary.code().expect("the refusal has a code of its own");
        assert_eq!(hugo.branches().observe(main).unwrap().revision(), at);
        let audited = hugo.branches().audit_log(None, 256).unwrap();
        let last = audited.last().expect("the refusal is audited");
        assert_eq!(last.operation(), Some(BranchAuditOperation::ApproveMerge));
        assert_eq!(last.principal().1, "hugo");
        assert_eq!(last.refusal_code(), Some(code));
        drop(hugo);

        let world = world.reopened();
        let admin = world.session("admin");
        let main = admin.branch();
        assert!(matches!(
            admin.branches().resume_review(proposal.id()).unwrap(),
            ResumedReview::Proposed(_)
        ));
        let approved = admin
            .branches()
            .approve_merge(main, &proposal, reviewed, at, key("admin"))
            .expect("a principal other than the proposer approves");
        assert_eq!(
            admin.branches().observe(main).unwrap().revision(),
            approved.settled_revision()
        );
        assert!(approved.settled_revision() > at);
    });
}

/// A session completed by one principal is approved by that principal, so a
/// branch under dual control refuses it and keeps the proposal for another.
#[test]
fn completing_a_review_alone_is_refused_under_dual_control() {
    on_each_medium("dual-control-complete", |world| {
        // Both sides assign before the serving branch forbids direct writes.
        let draft = cut(&world, "draft").branch();
        let on_draft = world.session("admin").on_branch(draft);
        assign(&on_draft, "carol-on-d2", 4, "approver", "D2");
        let admin = world.session("admin");
        assign(&admin, "carol-on-d2", 4, "reader", "D2");
        let main = admin.branch();
        admin
            .branches()
            .set_protection(main, dual_control())
            .unwrap();
        drop((admin, on_draft));
        let hugo = world.session("hugo");
        let at = hugo.branches().observe(main).unwrap().revision();
        let ProposeOutcome::Conflicted(mut session) = hugo
            .branches()
            .propose_merge(main, at, draft, key("roles"))
            .unwrap()
        else {
            panic!("the roles conflict");
        };
        while let Some(conflict) = session.next_unresolved(&hugo).unwrap() {
            session
                .resolve_field(&hugo, conflict.take_source().unwrap())
                .unwrap();
        }
        let sealed = session.seal(&hugo).map_err(|(_, denial)| denial).unwrap();
        let Err(refused) = sealed.complete(&hugo, at, key("alone")) else {
            panic!("a proposer completing alone is refused");
        };
        let CompleteRefused::NotSettled(proposal, denial) = refused else {
            panic!("the draft was proposed before its approval refused");
        };
        assert_distinct_approver_required(&denial);
        let admin = world.session("admin");
        let reviewed = admin
            .branches()
            .review_packet(proposal.id())
            .unwrap()
            .digest();
        admin
            .branches()
            .approve_merge(main, &proposal, reviewed, at, key("second"))
            .expect("another principal approves the completed review");
    });
}

/// Resolving and sealing another principal's review authors it: the resolver
/// completing it alone is refused, and a principal that authored none of it
/// lands the proposal that completion left.
#[test]
fn a_resolver_of_another_principals_review_cannot_complete_it_alone() {
    on_each_medium("dual-control-resolver-completes", |world| {
        let (main, review) = conflicted_by_reader(&world);
        let sealed = sealed_by(&world, "hugo", review);
        let hugo = world.session("hugo");
        let at = hugo.branches().observe(main).unwrap().revision();
        let Err(refused) = sealed.complete(&hugo, at, key("resolver")) else {
            panic!("a resolver completing alone is refused");
        };
        let CompleteRefused::NotSettled(proposal, denial) = refused else {
            panic!("the draft was proposed before its approval refused");
        };
        assert_distinct_approver_required(&denial);
        assert_eq!(hugo.branches().observe(main).unwrap().revision(), at);
        drop(hugo);
        let admin = world.session("admin");
        let reviewed = admin
            .branches()
            .review_packet(proposal.id())
            .unwrap()
            .digest();
        let approved = admin
            .branches()
            .approve_merge(main, &proposal, reviewed, at, key("third"))
            .expect("a principal that authored none of the review lands it");
        assert!(approved.settled_revision() > at);
    });
}

/// Submitting another principal's sealed review authors it too, and the Home
/// remembers who did: the submitter's approval is refused before and after a
/// Directory Home reopens, and a principal that authored none of it lands it.
#[test]
fn a_submitter_of_another_principals_review_cannot_approve_it_after_reopening() {
    on_each_medium("dual-control-resolver-submits", |world| {
        let (main, review) = conflicted_by_reader(&world);
        let sealed = sealed_by(&world, "hugo", review);
        let hugo = world.session("hugo");
        let at = hugo.branches().observe(main).unwrap().revision();
        let proposal = sealed
            .submit_proposal(&hugo)
            .map_err(|(_, denial)| denial)
            .unwrap();
        let reviewed = hugo
            .branches()
            .review_packet(proposal.id())
            .unwrap()
            .digest();
        let refused = hugo
            .branches()
            .approve_merge(main, &proposal, reviewed, at, key("submitter"))
            .unwrap_err();
        assert_distinct_approver_required(&refused);
        drop(hugo);

        let world = world.reopened();
        let hugo = world.session("hugo");
        let main = hugo.branch();
        let ResumedReview::Proposed(proposal) = hugo.branches().resume_review(review).unwrap()
        else {
            panic!("the submitted review is still proposed");
        };
        let refused = hugo
            .branches()
            .approve_merge(main, &proposal, reviewed, at, key("submitter-again"))
            .unwrap_err();
        assert_distinct_approver_required(&refused);
        assert_eq!(hugo.branches().observe(main).unwrap().revision(), at);
        drop(hugo);
        let admin = world.session("admin");
        let approved = admin
            .branches()
            .approve_merge(main, &proposal, reviewed, at, key("third"))
            .expect("a principal that authored none of the review lands it");
        assert_eq!(
            admin.branches().observe(main).unwrap().revision(),
            approved.settled_revision()
        );
    });
}
