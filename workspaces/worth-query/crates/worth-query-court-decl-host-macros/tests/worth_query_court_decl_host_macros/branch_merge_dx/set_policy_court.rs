//! What a merge makes of set members both sides added and removed.
use worth_query_host::facade::branches::{ConflictKind, ConflictSubject, MergeDenial};

use super::*;

const HEAVY: &str = "heavy";
const COLD: &str = "cold";

fn label(label: &str) -> Edit {
    Edit::Label(label.to_owned())
}

fn unlabel(label: &str) -> Edit {
    Edit::Unlabel(label.to_owned())
}

#[test]
fn adds_and_removes_of_different_members_both_survive() {
    on_each_medium("set-disjoint", |room| {
        let (main, side) = (room.main(), room.cut(room.main(), "side"));
        room.edit(main, "bolt", label(COLD));
        room.edit(side, "bolt", unlabel(HEAVY));
        room.edit(side, "bolt", label("fragile"));
        room.edit(side, "nut", label(COLD));
        let room = room.reopened();
        let (main, side) = (room.main(), room.branch("side"));
        room.merged(main, side);
        let room = room.reopened();
        assert_eq!(room.labels(room.main(), "bolt"), [COLD, "fragile"]);
        assert_eq!(room.labels(room.main(), "nut"), [COLD]);
    });
}

/// S3: an add that had seen the remove is not concurrent with it.
#[test]
fn a_member_added_again_after_its_remove_was_merged_stays() {
    on_each_medium("a-member-added-again-after-its-remove-was-merged", |room| {
        let (main, side) = (room.main(), room.cut(room.main(), "side"));
        room.edit(side, "bolt", unlabel(HEAVY));
        room.merged(main, side);
        assert!(room.labels(main, "bolt").is_empty());
        room.edit(main, "bolt", label(HEAVY));
        room.merged(side, main);
        assert_eq!(room.labels(side, "bolt"), [HEAVY]);
        room.edit(side, "nut", label(HEAVY));
        room.merged(main, side);
        assert_eq!(room.labels(main, "bolt"), [HEAVY]);
        assert_eq!(room.labels(main, "nut"), [HEAVY]);
    });
}

#[test]
fn an_add_and_a_remove_that_did_not_see_each_other_conflict() {
    on_each_medium("an-add-and-a-remove-that-did-not-see-each-other-", |room| {
        let (main, side) = (room.main(), room.cut(room.main(), "side"));
        room.edit(side, "bolt", unlabel(HEAVY));
        room.edit(main, "bolt", unlabel(HEAVY));
        room.edit(main, "bolt", label(HEAVY));
        for (into, from) in [(main, side), (side, main)] {
            let conflicts = room.conflicts(into, from);
            let [conflict] = conflicts.as_slice() else {
                panic!("one member conflicts: {conflicts:?}");
            };
            assert_eq!(conflict.kind(), ConflictKind::ConcurrentAddRemove);
            let ConflictSubject::Relation { kind, from, to, .. } = conflict.subject() else {
                panic!("a set's member conflicts: {conflict:?}");
            };
            assert_eq!(
                (kind.as_str(), from.kind(), to.kind()),
                ("Labelled", Some("Item"), Some("Label"))
            );
        }
    });
}

/// Two branches that add one member hold two adds of it, and a remove of the
/// merged set removes what it has seen: both.
#[test]
fn a_member_both_sides_added_is_one_member_and_is_removed_whole() {
    in_memory(|room| {
        let (main, side) = (room.main(), room.cut(room.main(), "side"));
        for branch in [main, side] {
            room.edit(branch, "nut", label(COLD));
        }
        room.merged(main, side);
        assert_eq!(room.labels(main, "nut"), [COLD]);
        let later = room.cut(main, "later");
        room.edit(later, "nut", unlabel(COLD));
        assert!(room.labels(later, "nut").is_empty());
        room.merged(main, later);
        assert!(room.labels(main, "nut").is_empty());
    });
}

#[test]
fn a_set_that_only_grows_keeps_every_add_and_refuses_a_removal() {
    on_each_medium("a-set-that-only-grows-keeps-every-add-and-refuse", |room| {
        let (main, side) = (room.main(), room.cut(room.main(), "side"));
        room.edit(main, "bolt", Edit::Restrict(HEAVY.to_owned()));
        room.edit(side, "bolt", Edit::Restrict(COLD.to_owned()));
        room.merged(main, side);
        assert_eq!(room.restrictions(main, "bolt"), [COLD, HEAVY]);
        room.edit(side, "bolt", Edit::Unrestrict(COLD.to_owned()));
        let head = room.item(main, "bolt");
        for refused in [
            room.merge(main, side).map(drop),
            room.preview(main, side).map(drop),
        ] {
            let Err(BranchDenial::Merge(MergeDenial::SetRemovalForbidden { relation })) = refused
            else {
                panic!("a removal is refused, not reported as a conflict: {refused:?}");
            };
            assert_eq!(relation, "Restricted");
        }
        assert_eq!(room.item(main, "bolt"), head);
    });
}

/// An edge that is no set's member: one both sides added is one edge, and a
/// remove one side made of an untouched edge is made.
#[test]
fn a_plain_edge_merges_by_what_it_joins() {
    in_memory(|room| {
        let main = room.main();
        room.edit(main, "bolt", Edit::Pin(HEAVY.to_owned(), 1));
        let side = room.cut(main, "side");
        for branch in [main, side] {
            room.edit(branch, "nut", Edit::Pin(COLD.to_owned(), 1));
        }
        room.edit(side, "bolt", Edit::Unpin(HEAVY.to_owned()));
        room.merged(main, side);
        assert_eq!(room.pins(main, "nut"), [COLD]);
        assert!(room.pins(main, "bolt").is_empty());
    });
}
