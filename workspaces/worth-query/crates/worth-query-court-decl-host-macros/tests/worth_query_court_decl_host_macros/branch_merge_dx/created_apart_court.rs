//! Records each side created under one unique key stay one record through every
//! later merge, though each side keeps its own identity of it.
use worth_query_host::facade::branches::{ConflictKind, ConflictSubject};

use super::*;

const WASHER: &str = "washer";

/// Each side stocks five washers, and main has merged both.
fn stocked_apart(room: &Stockroom) -> (Branch, Branch) {
    let (main, side) = (room.main(), room.cut(room.main(), "side"));
    for branch in [main, side] {
        let title = WASHER.to_owned();
        room.edit(branch, WASHER, Edit::Stock { title, on_hand: 5 });
    }
    room.merged(main, side);
    assert_eq!(room.on_hand(main, WASHER), 10);
    (main, side)
}

#[test]
fn a_merge_back_carries_what_both_sides_counted() {
    on_each_medium("created-apart-back", |room| {
        stocked_apart(&room);
        let room = room.reopened();
        let (main, side) = (room.main(), room.branch("side"));
        room.merged(side, main);
        assert_eq!(room.on_hand(side, WASHER), 10);
        for branch in [main, side] {
            room.edit(branch, WASHER, Edit::Receive(-1));
        }
        room.merged(main, side);
        room.merged(side, main);
        for branch in [main, side] {
            assert_eq!(room.on_hand(branch, WASHER), 8);
        }
    });
}

#[test]
fn a_later_edit_of_either_identity_merges_again() {
    in_memory(|room| {
        let (main, side) = stocked_apart(&room);
        room.edit(side, WASHER, Edit::Receive(-2));
        room.merged(main, side);
        assert_eq!(room.on_hand(main, WASHER), 8);
        room.edit(main, WASHER, Edit::Receive(1));
        room.edit(side, WASHER, Edit::Receive(-3));
        room.merged(main, side);
        room.merged(side, main);
        for branch in [main, side] {
            assert_eq!(room.on_hand(branch, WASHER), 6);
        }
    });
}

/// The item itself is untouched, and its twin still holds the edge's end.
#[test]
fn an_edge_added_to_one_identity_reaches_the_other() {
    in_memory(|room| {
        let (main, side) = stocked_apart(&room);
        room.merged(side, main);
        room.edit(side, "nut", Edit::Reshelve("B2".to_owned()));
        room.merged(main, side);
        room.edit(main, WASHER, Edit::Label("cold".to_owned()));
        room.edit(main, WASHER, Edit::Pin("heavy".to_owned(), 1));
        room.merged(side, main);
        assert_eq!(room.labels(side, WASHER), ["cold"]);
        assert_eq!(room.pins(side, WASHER), ["heavy"]);
    });
}

/// A branch that still holds the merged branch's identity has lost nothing to a
/// side that never held it, though that side merged commits that touched it.
#[test]
fn a_third_branch_merges_the_identity_it_inherited() {
    in_memory(|room| {
        let (main, side) = (room.main(), room.cut(room.main(), "side"));
        for branch in [main, side] {
            let title = WASHER.to_owned();
            room.edit(branch, WASHER, Edit::Stock { title, on_hand: 5 });
        }
        let third = room.cut(side, "third");
        room.edit(side, WASHER, Edit::Reshelve("B2".to_owned()));
        room.edit(main, WASHER, Edit::Reshelve("B2".to_owned()));
        room.merged(main, side);
        room.edit(third, WASHER, Edit::Retitle("flat washer".to_owned()));
        room.merged(main, third);
        let washer = room.item(main, WASHER).expect("one washer");
        assert_eq!((washer.title.as_str(), washer.on_hand), ("flat washer", 10));
    });
}

/// A removal of one identity is a removal of the record, so it conflicts with
/// what the other identity gained, and is made once both agree.
#[test]
fn a_removal_of_one_identity_is_not_lost() {
    in_memory(|room| {
        let (main, side) = stocked_apart(&room);
        room.edit(side, WASHER, Edit::Discard);
        for (into, from, expected) in [
            (main, side, ConflictKind::ModifyDelete),
            (side, main, ConflictKind::DeleteModify),
        ] {
            let conflicts = room.conflicts(into, from);
            let [conflict] = conflicts.as_slice() else {
                panic!("the washer conflicts: {conflicts:?}");
            };
            assert_eq!(conflict.kind(), expected);
            assert!(matches!(
                conflict.subject(),
                ConflictSubject::EntityLifecycle { .. }
            ));
        }
    });
    for removed_on_side in [true, false] {
        in_memory(|room| {
            let (main, side) = stocked_apart(&room);
            room.merged(side, main);
            let (from, into) = match removed_on_side {
                true => (side, main),
                false => (main, side),
            };
            room.edit(from, WASHER, Edit::Discard);
            room.merged(into, from);
            assert!(room.item(into, WASHER).is_none());
        });
    }
}

/// One identity removed and its key reused is not the record it replaced.
#[test]
fn a_replacement_of_one_identity_is_reported() {
    in_memory(|room| {
        let (main, side) = stocked_apart(&room);
        let title = "new washer".to_owned();
        room.edit(side, WASHER, Edit::Discard);
        room.edit(side, WASHER, Edit::Stock { title, on_hand: 1 });
        for (into, from) in [(main, side), (side, main)] {
            assert!(!room.conflicts(into, from).is_empty());
        }
    });
}
