//! A merge is the one that was reviewed: those branches, that way around, at those
//! heads.
use worth_query_host::facade::branches::{MergeReview, MergeSide};

use super::*;

fn title(title: &str) -> Edit {
    Edit::Retitle(title.to_owned())
}

/// What a client keeps of a preview, and sends back.
fn reviewed(room: &Stockroom, into: Branch, from: Branch) -> MergeReview {
    let Ok(PreviewOutcome::Preview(preview)) = room.preview(into, from) else {
        panic!("the preview decides");
    };
    let kept = preview.review().expect("a whole preview").to_string();
    kept.parse().expect("a review reads back")
}

fn report_code(denial: &BranchDenial) -> &'static str {
    use worth_query_host::facade::Reportable as _;
    denial.report_code().as_str()
}

#[test]
fn a_review_that_was_sent_away_merges_what_was_reviewed() {
    on_each_medium("review-kept", |room| {
        let side = room.cut(room.main(), "side");
        room.edit(side, "bolt", title("long bolt"));
        let review = reviewed(&room, room.main(), side);
        let written = review.to_string();
        // A Memory Home's reviews last as long as the Home does.
        let room = room.reopened();
        let (main, side) = (room.main(), room.branch("side"));
        let session = room.session();
        let merged = session.branches().merge(main, side, &review);
        assert!(
            matches!(merged, Ok(MergeOutcome::Merged { .. })),
            "{merged:?}"
        );
        assert_eq!(room.item(main, "bolt").unwrap().title, "long bolt");
        for spoiled in ["", "wm1", &written[1..], &written.replace("wm1.", "wm1.0")] {
            assert!(spoiled.parse::<MergeReview>().is_err(), "{spoiled}");
        }
    });
}

#[test]
fn a_head_past_the_reviewed_one_is_refused_by_the_side_it_is_of() {
    on_each_medium("review-moved", |room| {
        let (main, side) = (room.main(), room.cut(room.main(), "side"));
        room.edit(side, "bolt", title("long bolt"));
        let review = reviewed(&room, main, side);
        room.edit(side, "bolt", title("unreviewed bolt"));
        let session = room.session();
        let moved = session.branches().merge(main, side, &review).unwrap_err();
        assert!(matches!(moved, BranchDenial::SourceMoved), "{moved:?}");
        let review = reviewed(&room, main, side);
        room.edit(main, "nut", title("wing nut"));
        let target_moved = session.branches().merge(main, side, &review).unwrap_err();
        assert!(
            matches!(target_moved, BranchDenial::Moved),
            "{target_moved:?}"
        );
        assert_ne!(report_code(&moved), report_code(&target_moved));
        assert_eq!(room.item(main, "bolt").unwrap().title, "bolt");
    });
}

/// The same name, the same number of moves, and another branch.
#[test]
fn a_branch_cut_again_under_its_name_is_not_the_one_reviewed() {
    on_each_medium("review-recut", |room| {
        let main = room.main();
        let cut = |titled: &str| {
            let side = room.cut(main, "side");
            room.edit(side, "bolt", title(titled));
            side
        };
        let side = cut("reviewed bolt");
        let review = reviewed(&room, main, side);
        let session = room.session();
        let branches = session.branches();
        let at = branches.observe(side).unwrap().revision();
        branches.delete_branch(&named("side")).unwrap();
        let recut = cut("unreviewed bolt");
        assert_eq!(branches.observe(recut).unwrap().revision(), at);
        let refused = branches.merge(main, recut, &review);
        assert!(
            matches!(
                refused,
                Err(BranchDenial::ReviewedOtherBranch(MergeSide::Source))
            ),
            "{refused:?}"
        );
        assert_eq!(room.item(main, "bolt").unwrap().title, "bolt");
    });
}

/// As many moves on each branch, so their numbers agree.
#[test]
fn a_review_merges_no_branches_the_other_way_around() {
    in_memory(|room| {
        let (main, side) = (room.main(), room.cut(room.main(), "side"));
        for titled in ["wing nut", "lock nut"] {
            room.edit(main, "nut", title(titled));
        }
        room.edit(side, "bolt", title("long bolt"));
        let session = room.session();
        let branches = session.branches();
        let at = [main, side].map(|of| branches.observe(of).unwrap().revision());
        assert_eq!(at[0], at[1]);
        let review = reviewed(&room, main, side);
        let refused = branches.merge(side, main, &review);
        assert!(
            matches!(refused, Err(BranchDenial::ReviewExchanged)),
            "{refused:?}"
        );
        let other = room.cut(main, "other");
        let refused = branches.merge(other, side, &review);
        assert!(
            matches!(
                refused,
                Err(BranchDenial::ReviewedOtherBranch(MergeSide::Target))
            ),
            "{refused:?}"
        );
        assert_eq!(room.item(side, "nut").unwrap().title, "nut");
    });
}

/// A caller without the ability learns nothing of the heads.
#[test]
fn the_ability_to_merge_is_asked_before_the_review_is_compared() {
    in_memory(|room| {
        let (main, side) = (room.main(), room.cut(room.main(), "side"));
        room.edit(side, "bolt", title("long bolt"));
        let review = reviewed(&room, main, side);
        room.edit(side, "bolt", title("unreviewed bolt"));
        let counsel = room.session_of("counsel");
        for (into, from) in [(main, side), (side, main)] {
            let refused = counsel.branches().merge(into, from, &review);
            assert!(
                matches!(refused, Err(BranchDenial::AbilityDenied(_))),
                "{refused:?}"
            );
        }
    });
}
