//! S17: the members of a set that one commit added or removed.
use worth_query_host::facade::branches::{
    CherryPickOptions, CherryPickParent, ConflictKind, MergeDenial,
};

use super::*;

const COLD: &str = "cold";
const HEAVY: &str = "heavy";

fn label(label: &str) -> Edit {
    Edit::Label(label.to_owned())
}

fn unlabel(label: &str) -> Edit {
    Edit::Unlabel(label.to_owned())
}

fn restrict(label: &str) -> Edit {
    Edit::Restrict(label.to_owned())
}

/// Two branches that add one member make two adds of it. Reverting one takes back
/// that one.
#[test]
fn reverting_one_add_of_a_member_keeps_an_independent_add_of_it() {
    on_each_medium("set-independent", |room| {
        room.cut(room.main(), "side");
        let ours = room.commit("main", "nut", label(COLD));
        let theirs = room.commit("side", "nut", label(COLD));
        room.merged(room.main(), room.branch("side"));
        let room = room.reopened();
        room.reverted("main", &ours);
        assert_eq!(room.labels(room.main(), "nut"), [COLD], "theirs stays");
        let room = room.reopened();
        room.reverted("main", &theirs);
        assert!(room.labels(room.main(), "nut").is_empty());
    });
}

/// A remove gives its member back as a new add, which a branch that merged the
/// remove has not removed.
#[test]
fn reverting_a_remove_adds_the_member_again_under_a_new_tag() {
    in_memory(|room| {
        let made = room.commit("main", "bolt", unlabel(HEAVY));
        room.cut(room.main(), "side");
        assert!(room.labels(room.main(), "bolt").is_empty());
        let revert = room.reverted("main", &made);
        assert_eq!(room.labels(room.main(), "bolt"), [HEAVY]);
        room.edit(room.branch("side"), "nut", label(COLD));
        room.merged(room.main(), room.branch("side"));
        assert_eq!(room.labels(room.main(), "bolt"), [HEAVY], "not removed");
        room.reverted("main", &revert);
        assert!(room.labels(room.main(), "bolt").is_empty());
    });
}

/// A pick carries the add it picks, so it and the branch it came from hold one.
#[test]
fn a_picked_add_is_the_add_it_was_picked_from() {
    in_memory(|room| {
        room.cut(room.main(), "side");
        let made = room.commit("side", "nut", label(COLD));
        room.picked("main", &made);
        assert_eq!(room.labels(room.main(), "nut"), [COLD]);
        room.edit(room.branch("side"), "nut", unlabel(COLD));
        room.merged(room.main(), room.branch("side"));
        assert!(
            room.labels(room.main(), "nut").is_empty(),
            "the remove had seen the add"
        );
    });
}

/// A picked add that was removed stays removed when its branch is merged, and a
/// pick of it again is an add of its own.
#[test]
fn a_picked_add_removed_since_is_not_given_back_by_a_merge() {
    in_memory(|room| {
        room.cut(room.main(), "side");
        let made = room.commit("side", "nut", label(COLD));
        room.picked("main", &made);
        room.edit(room.main(), "nut", unlabel(COLD));
        room.edit(room.branch("side"), "nut", Edit::Receive(1));
        room.merged(room.main(), room.branch("side"));
        assert!(room.labels(room.main(), "nut").is_empty());
        assert_eq!(room.on_hand(room.main(), "nut"), 101);
        let redundant = CherryPickOptions::default().allow_redundant_pick();
        let again = room.pick("main", &made, CherryPickParent::Single, redundant);
        room.applied("main", again);
        assert_eq!(room.labels(room.main(), "nut"), [COLD]);
    });
}

#[test]
fn a_picked_remove_that_raced_an_add_conflicts() {
    on_each_medium("a-picked-remove-that-raced-an-add-conflicts", |room| {
        room.cut(room.main(), "side");
        let made = room.commit("side", "bolt", unlabel(HEAVY));
        room.edit(room.main(), "bolt", unlabel(HEAVY));
        room.edit(room.main(), "bolt", label(HEAVY));
        let conflicts = room.patch_conflicts("main", |room| {
            room.pick(
                "main",
                &made,
                CherryPickParent::Single,
                CherryPickOptions::default(),
            )
        });
        let [conflict] = conflicts.as_slice() else {
            panic!("one member conflicts: {conflicts:?}");
        };
        assert_eq!(conflict.kind(), ConflictKind::ConcurrentAddRemove);
        assert_eq!(room.labels(room.main(), "bolt"), [HEAVY]);
    });
}

/// A member added on a branch before the picked commit is not part of it, and one
/// it removed that the target never had is no change there.
#[test]
fn a_pick_neither_adds_nor_removes_what_its_commit_did_not() {
    in_memory(|room| {
        room.cut(room.main(), "side");
        let side = room.branch("side");
        room.edit(side, "nut", label("fragile"));
        let made = room.commit("side", "nut", label(COLD));
        room.edit(side, "nut", label(HEAVY));
        let removed = room.commit("side", "nut", unlabel("fragile"));
        room.picked("main", &made);
        assert_eq!(room.labels(room.main(), "nut"), [COLD]);
        room.picked("main", &removed);
        assert_eq!(room.labels(room.main(), "nut"), [COLD]);
    });
}

#[test]
fn an_add_to_a_set_that_only_grows_is_never_reverted() {
    on_each_medium("set-union", |room| {
        let made = room.commit("main", "bolt", restrict(HEAVY));
        room.edit(room.main(), "bolt", restrict(COLD));
        let room = room.reopened();
        let denial = room.refused("main", |room| {
            room.revert("main", &made, CherryPickParent::Single)
        });
        let MergeDenial::RevertDisallowedByPolicy { relation } = denial else {
            panic!("the set only grows: {denial:?}");
        };
        assert_eq!(relation, "Restricted");
        assert_eq!(room.restrictions(room.main(), "bolt"), [COLD, HEAVY]);
    });
}

/// A pick that adds to such a set is made, and one that removes is refused.
#[test]
fn a_pick_to_a_set_that_only_grows_adds_and_never_removes() {
    in_memory(|room| {
        room.cut(room.main(), "side");
        let added = room.commit("side", "bolt", restrict(HEAVY));
        let removed = room.commit("side", "bolt", Edit::Unrestrict(HEAVY.to_owned()));
        room.picked("main", &added);
        assert_eq!(room.restrictions(room.main(), "bolt"), [HEAVY]);
        let denial = room.refused("main", |room| {
            room.pick(
                "main",
                &removed,
                CherryPickParent::Single,
                CherryPickOptions::default(),
            )
        });
        assert!(
            matches!(denial, MergeDenial::SetRemovalForbidden { .. }),
            "{denial:?}"
        );
    });
}
