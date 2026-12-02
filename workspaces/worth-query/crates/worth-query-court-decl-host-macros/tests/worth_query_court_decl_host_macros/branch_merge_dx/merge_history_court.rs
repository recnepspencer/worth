//! Which heads merge, and how their history decides.
use worth_query_host::facade::branches::{BranchProtection, ConflictKind};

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

/// Two merges each way leave two bases. Where both bases lead to one value it
/// is taken; where each leads to its own, none is.
#[test]
fn a_criss_cross_takes_only_what_every_base_agrees_on() {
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
        let preview = room.merged(main, side);
        assert_eq!(preview.bases().len(), 2, "two bases, neither an ancestor");
        assert_eq!(room.on_hand(main, "bolt"), 50, "every event once");
        assert_eq!(room.item(main, "nut").unwrap().shelf, "B2");
    });
}

/// M2. One branch put back what the other's merge had changed, so each base
/// says another side changed the title alone.
#[test]
fn a_criss_cross_whose_bases_part_is_a_conflict() {
    on_each_medium("a-criss-cross-whose-bases-part-is-a-conflict", |room| {
        let main = room.main();
        let side = room.cut(main, "side");
        room.edit(main, "bolt", title("main bolt"));
        room.edit(side, "nut", title("side nut"));
        let (old_main, old_side) = (room.cut(main, "old-main"), room.cut(side, "old-side"));
        room.merged(main, old_side);
        room.merged(side, old_main);
        // At main's old head the title is "main bolt"; at side's, "bolt".
        room.edit(side, "bolt", title("bolt"));
        let conflicts = room.conflicts(main, side);
        let [conflict] = conflicts.as_slice() else {
            panic!("the title conflicts: {conflicts:?}");
        };
        assert_eq!(conflict.kind(), ConflictKind::BothModified);
        assert!(conflict.bases_disagree());
    });
}
