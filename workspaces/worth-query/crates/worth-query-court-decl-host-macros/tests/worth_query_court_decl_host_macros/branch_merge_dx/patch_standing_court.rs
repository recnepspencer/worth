//! S17: a branch holds a change as many times as it was applied and not undone.
//!
//! Every court reads the counter after each step, because a count that leaves the
//! values its applications allow is what a wrong standing does.
use worth_query_host::facade::branches::{
    CherryPickOptions, CherryPickParent, MergeDenial, PatchOutcome,
};

use super::patching::Made;
use super::*;

const SINGLE: CherryPickParent = CherryPickParent::Single;

/// One commit of `side` that adds five to the bolt's balance, and its pick on main.
fn picked(room: &Stockroom) -> (Made, Made) {
    room.cut(room.main(), "side");
    let made = room.commit("side", "bolt", Edit::Adjust(5));
    let first = room.picked("main", &made);
    assert_eq!(room.balance("main", "bolt"), 5);
    (made, first)
}

fn reverted_to(room: &Stockroom, made: &Made, left: i64) -> Made {
    let revert = room.reverted("main", made);
    assert_eq!(room.balance("main", "bolt"), left);
    revert
}

fn picked_to(room: &Stockroom, made: &Made, left: i64) -> Made {
    let picked = room.picked("main", made);
    assert_eq!(room.balance("main", "bolt"), left);
    picked
}

fn picked_once_more(room: &Stockroom, made: &Made, left: i64) -> Made {
    let redundant = CherryPickOptions::default().allow_redundant_pick();
    let again = room.pick("main", made, SINGLE, redundant);
    let again = room.applied("main", again);
    assert_eq!(room.balance("main", "bolt"), left);
    again
}

/// Neither the change nor anything that stood for it is undone any further.
fn all_undone(room: &Stockroom, made: &[&Made]) {
    for made in made {
        let denial = room.refused("main", |room| room.revert("main", made, SINGLE));
        assert!(
            matches!(denial, MergeDenial::AlreadyCompensated),
            "{denial:?}"
        );
    }
    assert_eq!(room.balance("main", "bolt"), 0);
}

fn already_applied(room: &Stockroom, made: &Made) {
    let left = room.balance("main", "bolt");
    let again = room.pick("main", made, SINGLE, CherryPickOptions::default());
    assert!(
        matches!(again, Ok(PatchOutcome::AlreadyApplied)),
        "{again:?}"
    );
    assert_eq!(room.balance("main", "bolt"), left);
}

#[test]
fn a_reapplied_change_is_undone_once_whichever_commit_names_it() {
    on_each_medium("standing-reapplied", |room| {
        let (made, first) = picked(&room);
        reverted_to(&room, &made, 0);
        let again = picked_to(&room, &made, 5);
        already_applied(&room, &made);
        let room = room.reopened();
        reverted_to(&room, &made, 0);
        all_undone(&room, &[&made, &first, &again]);
        let last = picked_to(&room, &made, 5);
        already_applied(&room, &made);
        already_applied(&room, &first);
        reverted_to(&room, &last, 0);
        all_undone(&room, &[&made, &first, &again, &last]);
    });
}

#[test]
fn a_change_picked_redundantly_is_undone_as_often_as_it_was_applied() {
    in_memory(|room| {
        let (made, first) = picked(&room);
        let twice = picked_once_more(&room, &made, 10);
        let thrice = picked_once_more(&room, &made, 15);
        reverted_to(&room, &made, 10);
        already_applied(&room, &made);
        reverted_to(&room, &twice, 5);
        reverted_to(&room, &made, 0);
        all_undone(&room, &[&made, &first, &twice, &thrice]);
    });
}

/// A pick, and a pick of that pick, are the change they began as.
#[test]
fn a_change_reapplied_by_its_pick_is_applied_under_every_name() {
    on_each_medium("standing-alias", |room| {
        let (made, first) = picked(&room);
        reverted_to(&room, &first, 0);
        let again = picked_to(&room, &first, 5);
        let room = room.reopened();
        already_applied(&room, &made);
        already_applied(&room, &first);
        already_applied(&room, &again);
        reverted_to(&room, &made, 0);
        all_undone(&room, &[&made, &first, &again]);
    });
}

/// A revert undone gives back what it took, and no more than once.
#[test]
fn a_revert_undone_beside_a_reapplication_is_bounded_too() {
    in_memory(|room| {
        let (made, _) = picked(&room);
        let revert = reverted_to(&room, &made, 0);
        reverted_to(&room, &revert, 5);
        let denial = room.refused("main", |room| room.revert("main", &revert, SINGLE));
        assert!(matches!(denial, MergeDenial::AlreadyCompensated));
        let again = reverted_to(&room, &made, 0);
        picked_to(&room, &made, 5);
        reverted_to(&room, &made, 0);
        let denial = room.refused("main", |room| room.revert("main", &made, SINGLE));
        assert!(matches!(denial, MergeDenial::AlreadyCompensated));
        reverted_to(&room, &again, 5);
    });
}
