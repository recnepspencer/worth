//! M7c-review-digest and S10: an approval settles exactly the reviewed draft,
//! and replaying it settles nothing more, before and after reopen.
use worth_query_host::facade::branches::{
    BranchProtection, BranchProtectionDenial, MergeDenial, ProposeOutcome, ResumedReview,
    ReviewDigest,
};

use super::reviewing::*;
use super::*;

#[test]
fn an_approval_of_any_digest_but_the_sealed_drafts_is_a_stale_review() {
    on_each_medium("review-stale-digest", |room| {
        let side = room.cut(room.main(), "side");
        room.edit(side, "bolt", retitle("side bolt"));
        let proposal = proposed(propose(&room, room.main(), side, "bolt"));
        let other = room.cut(room.main(), "other");
        room.edit(other, "nut", retitle("wing nut"));
        let unrelated = proposed(propose(&room, room.main(), other, "nut"));
        let at = head(&room, room.main());
        let reviewed = digest(&room, &proposal);
        let mut flipped = reviewed.bytes();
        flipped[0] ^= 1;
        for stale in [ReviewDigest::from_bytes(flipped), digest(&room, &unrelated)] {
            let refused = approve(&room, &proposal, stale, at, "stale").unwrap_err();
            assert!(matches!(refused, BranchDenial::StaleReview), "{refused:?}");
        }
        assert_eq!(head(&room, room.main()), at, "a stale review moves nothing");
        // The packet is made again from the pinned heads, byte for byte.
        assert_eq!(digest(&room, &proposal), reviewed);
        approve(&room, &proposal, reviewed, at, "fresh").expect("the reviewed digest settles");
    });
}

#[test]
fn a_branch_that_needs_a_bound_review_takes_only_an_approved_draft() {
    on_each_medium("review-bound", |room| {
        let main = room.main();
        room.session()
            .branches()
            .set_protection(
                main,
                BranchProtection::protected().require_bound_review_packet(),
            )
            .expect("the owner protects main");
        let side = room.cut(main, "side");
        room.edit(side, "bolt", retitle("side bolt"));
        let direct = room.merge(main, side).unwrap_err();
        assert!(
            matches!(
                direct,
                BranchDenial::Merge(MergeDenial::Protected(
                    BranchProtectionDenial::BoundReviewRequired
                ))
            ),
            "{direct:?}"
        );
        let proposal = proposed(propose(&room, main, side, "bound"));
        let at = head(&room, main);
        let reviewed = digest(&room, &proposal);
        approve(&room, &proposal, reviewed, at, "bound").expect("an approved draft settles");
        assert_eq!(room.item(main, "bolt").unwrap().title, "side bolt");
    });
}

#[test]
fn replaying_an_approval_settles_it_once_before_and_after_reopen() {
    on_each_medium("review-replay", |room| {
        let side = room.cut(room.main(), "side");
        room.edit(side, "bolt", retitle("side bolt"));
        let proposal = proposed(propose(&room, room.main(), side, "replayed"));
        let id = proposal.id();
        let again = proposed(propose(&room, room.main(), side, "replayed"));
        assert_eq!(
            again.id(),
            id,
            "proposing again under the key returns the proposal"
        );
        let at = head(&room, room.main());
        let reviewed = digest(&room, &proposal);
        let landed = approve(&room, &proposal, reviewed, at, "once").unwrap();
        assert_eq!(
            approve(&room, &proposal, reviewed, at, "once").unwrap(),
            landed
        );
        let room = room.reopened();
        let ResumedReview::Settled { revision } =
            room.session().branches().resume_review(id).unwrap()
        else {
            panic!("the review is settled");
        };
        assert_eq!(revision, landed);
        // Proposing again under the key answers what the review became.
        let side = room.branch("side");
        let replayed = room
            .session()
            .branches()
            .propose_merge(room.main(), at, side, key("replayed"))
            .unwrap();
        assert!(matches!(
            replayed,
            ProposeOutcome::Resumed(ResumedReview::Settled { revision }) if revision == landed
        ));
        assert_eq!(
            approve(&room, &proposal, reviewed, at, "once").unwrap(),
            landed
        );
        let refused = approve(&room, &proposal, reviewed, at, "another").unwrap_err();
        assert!(
            matches!(refused, BranchDenial::ReviewSettled),
            "{refused:?}"
        );
        let other_digest = ReviewDigest::from_bytes([3; 32]);
        let refused = approve(&room, &proposal, other_digest, at, "once").unwrap_err();
        assert!(
            matches!(refused, BranchDenial::StaleReview),
            "a replay names the reviewed digest"
        );
        assert_eq!(head(&room, room.main()), landed, "settled at most once");
    });
}

#[test]
fn a_first_proposal_against_a_moved_target_is_refused_as_moved() {
    on_each_medium("a-first-proposal-against-a-moved-target-is-refus", |room| {
        let side = room.cut(room.main(), "side");
        room.edit(side, "bolt", retitle("side bolt"));
        let stale = head(&room, room.main());
        room.edit(room.main(), "nut", retitle("wing nut"));
        let refused = room
            .session()
            .branches()
            .propose_merge(room.main(), stale, side, key("late"))
            .err()
            .expect("the target moved before anything was reviewed");
        assert!(matches!(refused, BranchDenial::Moved), "{refused:?}");
    });
}

/// A conflict of a record's life takes no side: proposing it opens no session
/// that could only be cancelled.
#[test]
fn a_proposal_whose_conflicts_take_no_side_records_nothing() {
    in_memory(|room| {
        let side = room.cut(room.main(), "side");
        room.edit(side, "bolt", Edit::Discard);
        room.edit(room.main(), "bolt", retitle("main bolt"));
        for _ in 0..2 {
            let outcome = propose(&room, room.main(), side, "lifecycle");
            let ProposeOutcome::Unresolvable(preview) = outcome else {
                panic!("a lifecycle conflict takes no side");
            };
            assert!(!preview.conflicts().is_empty());
        }
    });
}
