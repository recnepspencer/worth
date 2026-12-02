//! Dual control: a branch whose protection requires a distinct approver takes no
//! merge its own proposer approved, however many abilities the proposer holds,
//! and takes the same proposal once another principal approves it.
use worth_query_host::facade::audit::BranchAuditOperation;
use worth_query_host::facade::branches::{
    BranchDenial, BranchProtection, BranchProtectionDenial, BranchRequestKey, MergeDenial,
    ProposeOutcome, ResumedReview,
};
use worth_query_host::facade::WorthQueryUserFacingRefusal;

use super::branch_catalog_court::cut;
use super::forked_home::on_each_medium;
use super::*;

fn key(text: &str) -> BranchRequestKey {
    BranchRequestKey::new(text).unwrap()
}

fn dual_control() -> BranchProtection {
    BranchProtection::protected()
        .forbid_direct_writes()
        .require_bound_review_packet()
        .require_distinct_approver()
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
        assert!(
            matches!(
                refused,
                BranchDenial::Merge(MergeDenial::Protected(
                    BranchProtectionDenial::DistinctApproverRequired
                ))
            ),
            "{refused:?}"
        );
        let summary = refused.user_summary();
        let code = summary.code().expect("the refusal has a code of its own");
        assert!(code.ends_with("distinct_approver_required"), "{code}");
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
        let worth_query_host::facade::branches::CompleteRefused::NotSettled(proposal, denial) =
            refused
        else {
            panic!("the draft was proposed before its approval refused");
        };
        assert!(
            matches!(
                denial,
                BranchDenial::Merge(MergeDenial::Protected(
                    BranchProtectionDenial::DistinctApproverRequired
                ))
            ),
            "{denial:?}"
        );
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
