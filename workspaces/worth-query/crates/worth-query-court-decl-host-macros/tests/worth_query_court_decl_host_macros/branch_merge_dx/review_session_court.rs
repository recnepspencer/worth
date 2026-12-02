//! S9: a durable review session serializes its resumers, a cancel and an
//! approval settle one of them, and a moved target keeps the proposal intact.
use worth_query_host::facade::branches::{ProposeOutcome, ResumedReview};

use super::reviewing::*;
use super::*;

#[test]
fn two_resumers_of_one_session_cannot_both_resolve_its_conflict() {
    on_each_medium("review-resumers", |room| {
        let side = retitled_apart(&room);
        let mut first = conflicted(propose(&room, room.main(), side, "agent-1"));
        let ResumedReview::Open(mut second) =
            room.session().branches().resume_review(first.id()).unwrap()
        else {
            panic!("a conflicted review resumes open");
        };
        assert_eq!(first.session_revision(), second.session_revision());
        let agent = room.session();
        let read_by_second = second.next_unresolved(&agent).unwrap().expect("a conflict");
        let read_by_first = first.next_unresolved(&agent).unwrap().expect("a conflict");
        first
            .resolve_field(&agent, read_by_first.take_source().unwrap())
            .unwrap();
        // The second resumer read the conflict at the revision the first moved past.
        let refused = second
            .resolve_field(&agent, read_by_second.take_target().unwrap())
            .unwrap_err();
        assert!(
            matches!(refused, BranchDenial::ReviewRevisionMoved { current: 1 }),
            "{refused:?}"
        );
        assert!(matches!(
            second.next_unresolved(&agent),
            Err(BranchDenial::ReviewRevisionMoved { current: 1 })
        ));
        // The first resolution stands across reopen: the resumed session has none left.
        let id = first.id();
        drop((first, second, agent));
        let room = room.reopened();
        let ResumedReview::Open(mut resumed) = room.session().branches().resume_review(id).unwrap()
        else {
            panic!("the review is still open");
        };
        assert!(resumed.next_unresolved(&room.session()).unwrap().is_none());
        let proposal = resolved_by_source(&room, resumed);
        let at = head(&room, room.main());
        let reviewed = digest(&room, &proposal);
        let landed = approve(&room, &proposal, reviewed, at, "settle-1").expect("approved");
        assert_eq!(landed.get(), at.get() + 1);
        assert_eq!(room.item(room.main(), "bolt").unwrap().title, "side bolt");
    });
}

#[test]
fn a_cancel_and_an_approval_of_one_proposal_settle_only_the_first() {
    on_each_medium("review-cancel-race", |room| {
        let side = room.cut(room.main(), "side");
        room.edit(side, "bolt", retitle("side bolt"));
        let cancelled = proposed(propose(&room, room.main(), side, "cancelled"));
        let ResumedReview::Proposed(approving) = resumed(&room, &cancelled) else {
            panic!("a clean proposal resumes proposed");
        };
        let (at, reviewed) = (head(&room, room.main()), digest(&room, &cancelled));
        cancelled
            .cancel(&room.session())
            .map_err(|(_, denial)| denial)
            .unwrap();
        let refused = approve(&room, &approving, reviewed, at, "late").unwrap_err();
        assert!(
            matches!(refused, BranchDenial::ReviewCancelled),
            "{refused:?}"
        );
        assert_eq!(
            head(&room, room.main()),
            at,
            "a cancelled proposal moves nothing"
        );

        let approved = proposed(propose(&room, room.main(), side, "approved"));
        let ResumedReview::Proposed(cancelling) = resumed(&room, &approved) else {
            panic!("a clean proposal resumes proposed");
        };
        let reviewed = digest(&room, &approved);
        approve(&room, &approved, reviewed, at, "first").expect("approved");
        let (_, refused) = cancelling.cancel(&room.session()).unwrap_err();
        assert!(
            matches!(refused, BranchDenial::ReviewRevisionMoved { .. }),
            "{refused:?}"
        );
        assert_eq!(head(&room, room.main()).get(), at.get() + 1, "settled once");
    });
}

#[test]
fn a_moved_target_keeps_the_proposal_and_a_fresh_proposal_settles() {
    on_each_medium("review-moved-target", |room| {
        let side = room.cut(room.main(), "side");
        room.edit(side, "bolt", retitle("side bolt"));
        let stale = proposed(propose(&room, room.main(), side, "stale"));
        let (at, reviewed) = (head(&room, room.main()), digest(&room, &stale));
        room.edit(room.main(), "nut", retitle("wing nut"));
        let moved = approve(&room, &stale, reviewed, at, "stale-settle").unwrap_err();
        let BranchDenial::ReviewedTargetMoved { current } = moved else {
            panic!("the target moved: {moved:?}");
        };
        assert_eq!(current.get(), at.get() + 1);
        assert!(
            matches!(resumed(&room, &stale), ResumedReview::Proposed(_)),
            "kept, still proposed"
        );
        let fresh = match room
            .session()
            .branches()
            .propose_merge(room.main(), current, side, key("fresh"))
            .unwrap()
        {
            ProposeOutcome::Proposed(fresh) => fresh,
            _ => panic!("the fresh proposal is clean"),
        };
        let reviewed = digest(&room, &fresh);
        approve(&room, &fresh, reviewed, current, "fresh-settle").expect("approved");
        let main = room.main();
        assert_eq!(room.item(main, "bolt").unwrap().title, "side bolt");
        assert_eq!(room.item(main, "nut").unwrap().title, "wing nut");
    });
}

#[test]
fn a_review_handle_only_acts_in_its_issuing_home() {
    on_each_medium("review-close-custody", |room| {
        let foreign = Stockroom::open(None, 0);
        let mut first = conflicted(propose(&room, room.main(), retitled_apart(&room), "first"));
        let mut other = conflicted(propose(
            &foreign,
            foreign.main(),
            retitled_apart(&foreign),
            "other",
        ));
        assert_eq!(
            first.id().ordinal(),
            other.id().ordinal(),
            "fixture ids collide"
        );
        let choice = first
            .next_unresolved(&room.session())
            .unwrap()
            .unwrap()
            .take_source()
            .unwrap();
        assert!(matches!(
            other.resolve_field(&foreign.session(), choice),
            Err(BranchDenial::ReviewNotFound)
        ));
        assert!(matches!(
            first.next_unresolved(&foreign.session()),
            Err(BranchDenial::ReviewNotFound)
        ));
        assert!(other.next_unresolved(&foreign.session()).unwrap().is_some());

        if room.path.is_some() {
            let id = first.id();
            let room = room.reopened();
            assert!(matches!(
                first.next_unresolved(&room.session()),
                Err(BranchDenial::ReviewNotFound)
            ));
            let ResumedReview::Open(mut resumed) =
                room.session().branches().resume_review(id).unwrap()
            else {
                panic!("the durable review resumes after close");
            };
            assert!(resumed.next_unresolved(&room.session()).unwrap().is_some());
        } else {
            room.session()
                .branches()
                .delete_branch(&named("side"))
                .unwrap();
            room.home
                .close_with(WorthQueryHomeCloseOptions::DEFAULT)
                .expect("a review is resumable data");
        }
    });
}
