//! Which heads merge, and how their history decides.
use worth_query_host::facade::branches::{AspectValue, BranchProtection, SemanticChange};

use super::*;

fn title(title: &str) -> Edit {
    Edit::Retitle(title.to_owned())
}

#[test]
fn a_source_the_target_already_holds_moves_nothing() {
    in_memory(|room| {
        let (main, side) = (room.main(), room.cut(room.main(), "side"));
        room.edit(main, "bolt", title("long bolt"));
        for next in ["wing nut", "lock nut"] {
            assert!(matches!(
                room.merge(main, side),
                Ok(MergeOutcome::AlreadyCurrent)
            ));
            assert!(matches!(
                room.preview(main, side),
                Ok(PreviewOutcome::AlreadyCurrent)
            ));
            room.edit(side, "nut", title(next));
            room.merged(main, side);
        }
    });
}

#[test]
fn a_merge_is_made_only_at_the_head_it_was_decided_for() {
    in_memory(|room| {
        let (main, side) = (room.main(), room.cut(room.main(), "side"));
        room.edit(side, "bolt", title("long bolt"));
        let session = room.session();
        let branches = session.branches();
        let Ok(PreviewOutcome::Preview(preview)) = room.preview(main, side) else {
            panic!("the preview decides");
        };
        room.edit(main, "nut", title("wing nut"));
        assert!(matches!(
            branches.merge(main, side, preview.review().unwrap()),
            Err(BranchDenial::Moved)
        ));
        assert_eq!(room.item(main, "bolt").unwrap().title, "bolt");
    });
}

/// A protected branch takes no direct write, and takes a merge.
#[test]
fn a_branch_that_requires_the_merge_ability_is_advanced_by_a_merge() {
    on_each_medium("protected", |room| {
        let (main, side) = (room.main(), room.cut(room.main(), "side"));
        let rules = BranchProtection::protected()
            .forbid_direct_writes()
            .require_merge_ability();
        room.session()
            .branches()
            .set_protection(main, rules)
            .expect("the owner protects main");
        room.edit(side, "bolt", title("long bolt"));
        room.merged(main, side);
        let room = room.reopened();
        assert_eq!(room.item(room.main(), "bolt").unwrap().title, "long bolt");
    });
}

/// Counter origins shared by two bases are counted once after a crossing.
#[test]
fn a_criss_cross_counts_each_authored_counter_event_once() {
    on_each_medium("criss-cross", |room| {
        let main = room.main();
        let side = room.cut(main, "side");
        room.edit(main, "bolt", Edit::Receive(-20));
        room.edit(side, "bolt", Edit::Receive(-20));
        room.edit(main, "nut", title("main nut"));
        // Each branch merges the other's earlier head, not its merge.
        let (old_main, old_side) = (room.cut(main, "old-main"), room.cut(side, "old-side"));
        room.merged(main, old_side);
        room.merged(side, old_main);
        for branch in [main, side] {
            assert_eq!(room.on_hand(branch, "bolt"), 60);
            assert_eq!(room.item(branch, "nut").unwrap().title, "main nut");
        }
        room.edit(main, "bolt", Edit::Receive(-5));
        room.edit(side, "bolt", Edit::Receive(-5));
        room.edit(side, "nut", Edit::Reshelve("B2".to_owned()));

        let room = room.reopened();
        let (main, side) = (room.main(), room.branch("side"));
        let session = room.session();
        let branches = session.branches();
        let PreviewOutcome::Preview(preview) = branches
            .preview_merge_with_target_changes(main, side)
            .unwrap()
        else {
            panic!("a counter merge is previewed");
        };
        let [SemanticChange::Field { before, after, .. }] = preview.target_changes().unwrap()
        else {
            panic!("the target changed only the counter");
        };
        assert_eq!(before.as_ref(), Some(&AspectValue::Int64(60)));
        assert_eq!(after.as_ref(), Some(&AspectValue::Int64(55)));
        let preview = room.merged(main, side);
        assert_eq!(preview.bases().len(), 2, "two bases, neither an ancestor");
        assert_eq!(room.on_hand(main, "bolt"), 50, "every event once");
        assert_eq!(room.item(main, "nut").unwrap().shelf, "B2");
    });
}

/// The side's edit restores the original title after both crossings held
/// the title from main.
#[test]
fn a_criss_cross_can_restore_a_value_that_precedes_the_crossing() {
    on_each_medium("criss-cross-restored-value", |room| {
        let main = room.main();
        let side = room.cut(main, "side");
        room.edit(main, "bolt", title("main bolt"));
        room.edit(side, "nut", title("side nut"));
        let (old_main, old_side) = (room.cut(main, "old-main"), room.cut(side, "old-side"));
        room.merged(main, old_side);
        room.merged(side, old_main);
        room.edit(side, "bolt", title("bolt"));
        room.merged(main, side);
        assert_eq!(room.item(main, "bolt").unwrap().title, "bolt");
    });
}
