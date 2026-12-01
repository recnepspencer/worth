//! Who may change a review: reading branches proposes and reads a review;
//! resolving, sealing, submitting, cancelling and approving it need the merge
//! ability, asked before anything of the review is read or changed.
use worth_query_host::facade::branches::{
    BranchAbility, BranchDenial, BranchRequestKey, MergeReviewId, ProposeOutcome, ResumedReview,
    ReviewDigest,
};

use super::branch_catalog_court::cut;
use super::forked_home::{on_each_medium, ForkedHome};
use super::*;

fn key(text: &str) -> BranchRequestKey {
    BranchRequestKey::new(text).unwrap()
}

/// Where a review is, as its Home recorded it: its kind and session revision.
fn recorded(world: &ForkedHome, review: MergeReviewId) -> (&'static str, u64) {
    match world
        .session("hugo")
        .branches()
        .resume_review(review)
        .unwrap()
    {
        ResumedReview::Open(session) => ("open", session.session_revision()),
        ResumedReview::Resolved(session) => ("sealed", session.session_revision()),
        ResumedReview::Proposed(_) => ("proposed", 0),
        ResumedReview::Settled { .. } => ("settled", 0),
        ResumedReview::Cancelled => ("cancelled", 0),
    }
}

/// `draft` and the serving branch each give one assignment another role, so a
/// merge of them conflicts on that field.
fn assigned_apart(
    world: &ForkedHome,
) -> worth_query_host::facade::product::WorthQueryProductBranch {
    let draft = cut(world, "draft").branch();
    assign(
        &world.session("admin").on_branch(draft),
        "carol-on-d2",
        4,
        "approver",
        "D2",
    );
    assign(&world.session("admin"), "carol-on-d2", 4, "reader", "D2");
    draft
}

#[test]
fn a_principal_that_may_only_read_branches_changes_no_session() {
    on_each_medium("review-read-only", |world| {
        let draft = assigned_apart(&world);
        // Revoking is a write of the serving branch, so it comes before the
        // proposal is made of it. Reading branches still proposes.
        revoke(&world.session("admin"), "hugo-merges-site");
        let hugo = world.session("hugo");
        let main = hugo.branch();
        let at = hugo.branches().observe(main).unwrap().revision();
        let ProposeOutcome::Conflicted(mut session) = hugo
            .branches()
            .propose_merge(main, at, draft, key("roles"))
            .unwrap()
        else {
            panic!("the roles conflict");
        };
        let before = recorded(&world, session.id());
        let conflict = session
            .next_unresolved(&hugo)
            .unwrap()
            .expect("reading needs no merge ability");
        let denied = session
            .resolve_field(&hugo, conflict.take_source().unwrap())
            .unwrap_err();
        assert!(
            matches!(denied, BranchDenial::AbilityDenied(BranchAbility::Merge)),
            "{denied:?}"
        );
        let (session, denied) = session.cancel(&hugo).unwrap_err();
        assert!(
            matches!(denied, BranchDenial::AbilityDenied(BranchAbility::Merge)),
            "{denied:?}"
        );
        let (session, denied) = session.seal(&hugo).err().expect("sealing is refused");
        assert!(
            matches!(denied, BranchDenial::AbilityDenied(BranchAbility::Merge)),
            "{denied:?}"
        );
        assert_eq!(
            recorded(&world, session.id()),
            before,
            "the session is where it was"
        );
    });
}

#[test]
fn an_approval_without_the_merge_ability_reads_and_changes_nothing() {
    on_each_medium("review-approval-authority", |world| {
        let draft = cut(&world, "draft").branch();
        assign(
            &world.session("admin").on_branch(draft),
            "carol-on-d3",
            4,
            "approver",
            "D3",
        );
        // Revoking is a write of the serving branch, so it comes first.
        revoke(&world.session("admin"), "hugo-merges-site");
        let hugo = world.session("hugo");
        let main = hugo.branch();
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
        let before = recorded(&world, proposal.id());
        // Any digest, right or wrong, is refused before the review is read.
        for (subject, ability) in [
            ("carol", BranchAbility::ReadBranches),
            ("ines", BranchAbility::ReadBranches),
        ] {
            for digest in [reviewed, ReviewDigest::from_bytes([9; 32])] {
                let session = world.session(subject);
                let denied =
                    session
                        .branches()
                        .approve_merge(main, &proposal, digest, at, key("x"));
                assert!(
                    matches!(denied, Err(BranchDenial::AbilityDenied(asked)) if asked == ability),
                    "{subject}: {denied:?}"
                );
            }
        }
        // Without the merge ability an approval stands on the program's reach,
        // and hugo reaches no record the draft touched.
        let denied = hugo
            .branches()
            .approve_merge(main, &proposal, reviewed, at, key("x"));
        assert!(
            matches!(denied, Err(BranchDenial::RebacReachInsufficient)),
            "{denied:?}"
        );
        assert_eq!(
            recorded(&world, proposal.id()),
            before,
            "the proposal is where it was"
        );
        assert_eq!(
            hugo.branches().observe(main).unwrap().revision(),
            at,
            "nothing moved"
        );
    });
}
