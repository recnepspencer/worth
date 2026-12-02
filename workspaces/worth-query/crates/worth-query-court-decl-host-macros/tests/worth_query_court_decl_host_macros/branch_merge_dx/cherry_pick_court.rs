//! S17: what picking one commit makes of another branch.
use worth_query_host::facade::branches::{
    CherryPickOptions, CherryPickParent, ConflictKind, MergeDenial, PatchOutcome,
};

use super::patching::Made;
use super::*;

fn title(title: &str) -> Edit {
    Edit::Retitle(title.to_owned())
}

fn already_applied(room: &Stockroom, into: &str, made: &Made) {
    let before = room.revision(room.called(into));
    let again = room.pick(
        into,
        made,
        CherryPickParent::Single,
        CherryPickOptions::default(),
    );
    assert!(
        matches!(again, Ok(PatchOutcome::AlreadyApplied)),
        "{again:?}"
    );
    assert_eq!(room.revision(room.called(into)), before, "nothing moved");
}

/// A pick makes one commit's change and no other commit's.
#[test]
fn a_pick_makes_the_change_of_its_commit_alone() {
    in_memory(|room| {
        room.cut(room.main(), "side");
        room.edit(room.branch("side"), "bolt", Edit::Receive(7));
        let made = room.commit("side", "bolt", title("hex bolt"));
        room.edit(room.branch("side"), "nut", title("wing nut"));
        room.edit(room.main(), "bolt", Edit::Reshelve("B2".to_owned()));
        room.picked("main", &made);
        let bolt = room.item(room.main(), "bolt").unwrap();
        assert_eq!(
            (bolt.title.as_str(), bolt.shelf.as_str(), bolt.on_hand),
            ("hex bolt", "B2", 100)
        );
        assert_eq!(room.item(room.main(), "nut").unwrap().title, "nut");
    });
}

/// A picked event keeps its identity, so whichever way the branches merge after,
/// and however often, it counts once.
#[test]
fn an_event_picked_and_then_merged_counts_once() {
    on_each_medium("pick-merge", |room| {
        let (main, side) = (room.main(), room.cut(room.main(), "side"));
        let made = room.commit("side", "bolt", Edit::Receive(1));
        room.picked("main", &made);
        assert_eq!(room.on_hand(main, "bolt"), 101);
        room.edit(side, "bolt", Edit::Receive(5));
        room.edit(main, "bolt", Edit::Receive(30));
        let room = room.reopened();
        let (main, side) = (room.main(), room.branch("side"));
        room.merged(main, side);
        assert_eq!(room.on_hand(main, "bolt"), 136);
        room.merged(side, main);
        assert_eq!(room.on_hand(side, "bolt"), 136);
        room.edit(side, "bolt", Edit::Receive(-6));
        let room = room.reopened();
        room.merged(room.main(), room.branch("side"));
        assert_eq!(room.on_hand(room.main(), "bolt"), 130);
        already_applied(&room, "main", &made);
    });
}

/// A pick onto a branch cut from the picker's own is the same event there too.
#[test]
fn a_pick_of_a_pick_is_still_the_event_it_began_as() {
    in_memory(|room| {
        room.cut(room.main(), "side");
        room.cut(room.main(), "third");
        let made = room.commit("side", "bolt", Edit::Receive(1));
        let picked = room.picked("third", &made);
        room.picked("main", &picked);
        already_applied(&room, "main", &made);
        for from in ["third", "side"] {
            room.merged(room.main(), room.branch(from));
            assert_eq!(room.on_hand(room.main(), "bolt"), 101, "{from}");
        }
    });
}

#[test]
fn a_redundant_pick_is_a_change_of_its_own_and_counts_again() {
    on_each_medium("a-redundant-pick-is-a-change-of-its-own-and-coun", |room| {
        room.cut(room.main(), "side");
        let made = room.commit("side", "bolt", Edit::Receive(1));
        room.edit(room.branch("side"), "bolt", Edit::Label("cold".to_owned()));
        room.picked("main", &made);
        already_applied(&room, "main", &made);
        let redundant = CherryPickOptions::default().allow_redundant_pick();
        let again = room.pick("main", &made, CherryPickParent::Single, redundant);
        let again = room.applied("main", again);
        assert_eq!(room.on_hand(room.main(), "bolt"), 102);
        room.merged(room.main(), room.branch("side"));
        assert_eq!(room.on_hand(room.main(), "bolt"), 102);
        room.reverted("main", &again);
        assert_eq!(room.on_hand(room.main(), "bolt"), 101, "the first stays");
    });
}

#[test]
fn a_pick_of_a_value_the_target_changed_conflicts() {
    in_memory(|room| {
        room.cut(room.main(), "side");
        let made = room.commit("side", "bolt", title("hex bolt"));
        room.edit(room.main(), "bolt", title("long bolt"));
        let conflicts = room.patch_conflicts("main", |room| {
            room.pick(
                "main",
                &made,
                CherryPickParent::Single,
                CherryPickOptions::default(),
            )
        });
        let [conflict] = conflicts.as_slice() else {
            panic!("only the title conflicts: {conflicts:?}");
        };
        assert_eq!(conflict.kind(), ConflictKind::BothModified);
        assert_eq!(
            room.item(room.main(), "bolt").unwrap().title,
            "long bolt",
            "the target's value stands"
        );
    });
}

/// Each parent of a merge gives a patch of its own: what the merge brought in, or
/// what it was brought into.
#[test]
fn a_merge_has_one_change_for_each_parent_and_must_be_told_which() {
    on_each_medium("pick-merge-parents", |room| {
        for name in ["side", "first", "second"] {
            room.cut(room.main(), name);
        }
        room.edit(room.main(), "bolt", Edit::Receive(1));
        room.edit(room.main(), "nut", Edit::Reshelve("B2".to_owned()));
        room.edit(room.branch("side"), "bolt", Edit::Receive(20));
        room.edit(room.branch("side"), "nut", title("wing nut"));
        room.merged(room.main(), room.branch("side"));
        let merge = room.kept_head("main");
        let room = room.reopened();
        for (into, index) in [("first", 0), ("second", 1)] {
            let parent = CherryPickParent::Mainline(index);
            let picked = room.pick(into, &merge, parent, CherryPickOptions::default());
            room.applied(into, picked);
        }
        let room = room.reopened();
        let held = |branch| {
            let (bolt, nut) = ("bolt", "nut");
            let branch = room.branch(branch);
            let nut = room.item(branch, nut).unwrap();
            (room.on_hand(branch, bolt), nut.title, nut.shelf)
        };
        assert_eq!(held("first"), (120, "wing nut".into(), "A1".into()));
        assert_eq!(held("second"), (101, "nut".into(), "B2".into()));
        for branch in ["first", "second"] {
            room.merged(room.branch(branch), room.main());
            assert_eq!(room.on_hand(room.branch(branch), "bolt"), 121);
        }
    });
}

#[test]
fn a_parent_a_commit_does_not_have_is_refused_by_name() {
    in_memory(|room| {
        for name in ["side", "target"] {
            room.cut(room.main(), name);
        }
        let ordinary = room.commit("side", "bolt", Edit::Receive(20));
        room.edit(room.main(), "nut", Edit::Receive(1));
        room.merged(room.main(), room.branch("side"));
        let merge = room.kept_head("main");
        let refused = |made: &Made, parent| {
            [
                room.refused("target", |room| {
                    room.pick("target", made, parent, CherryPickOptions::default())
                }),
                room.refused("main", |room| room.revert("main", made, parent)),
            ]
        };
        for denial in refused(&merge, CherryPickParent::Single) {
            assert!(matches!(denial, MergeDenial::ParentNotNamed), "{denial:?}");
        }
        for (made, index) in [(&merge, 2), (&ordinary, 1), (&ordinary, u8::MAX)] {
            for denial in refused(made, CherryPickParent::Mainline(index)) {
                let MergeDenial::NoSuchParent { index: named } = denial else {
                    panic!("the parent is refused: {denial:?}");
                };
                assert_eq!(named, index);
            }
        }
    });
}
