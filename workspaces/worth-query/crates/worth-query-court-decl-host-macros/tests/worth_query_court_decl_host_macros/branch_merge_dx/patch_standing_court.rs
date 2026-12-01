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

fn balances(room: &Stockroom) -> (i64, i64) {
    (room.balance("main", "bolt"), room.balance("main", "nut"))
}

/// Two commits reapplied as one change, and one of them undone, are neither there
/// nor not: the one still there is not applied a second time, nor the other undone.
#[test]
fn a_reapplied_merge_half_undone_is_neither_picked_nor_reverted() {
    on_each_medium("standing-half-undone", |room| {
        let mainline = CherryPickParent::Mainline(0);
        room.cut(room.main(), "side");
        let bolt = room.commit("side", "bolt", Edit::Adjust(5));
        let nut = room.commit("side", "nut", Edit::Adjust(7));
        room.merged(room.main(), room.branch("side"));
        let merge = room.kept_head("main");
        let revert = room.revert("main", &merge, mainline);
        room.applied("main", revert);
        assert_eq!(balances(&room), (0, 0));
        let again = room.pick("main", &merge, mainline, CherryPickOptions::default());
        let again = room.applied("main", again);
        assert_eq!(balances(&room), (5, 7));
        room.reverted("main", &bolt);
        assert_eq!(balances(&room), (0, 7));

        let room = room.reopened();
        for (made, parent) in [(&again, SINGLE), (&merge, mainline)] {
            let picked = room.refused("main", |room| {
                room.pick("main", made, parent, CherryPickOptions::default())
            });
            let reverted = room.refused("main", |room| room.revert("main", made, parent));
            for denial in [picked, reverted] {
                assert!(
                    matches!(denial, MergeDenial::PartlyCompensated),
                    "{denial:?}"
                );
            }
        }
        assert_eq!(balances(&room), (0, 7));

        // With the other undone too, the whole change is, and can be applied again.
        room.reverted("main", &nut);
        assert_eq!(balances(&room), (0, 0));
        let denial = room.refused("main", |room| room.revert("main", &again, SINGLE));
        assert!(
            matches!(denial, MergeDenial::AlreadyCompensated),
            "{denial:?}"
        );
        room.picked("main", &again);
        assert_eq!(balances(&room), (5, 7));
    });
}

/// A merge whose target brought only a pick of what its source made changed nothing
/// beside that source.
#[test]
fn a_merge_that_brought_its_source_nothing_has_nothing_to_undo() {
    on_each_medium("standing-empty", |room| {
        let beside = CherryPickParent::Mainline(1);
        picked(&room);
        room.commit("side", "nut", Edit::Adjust(7));
        room.merged(room.main(), room.branch("side"));
        let merge = room.kept_head("main");
        assert_eq!(balances(&room), (5, 7));

        let room = room.reopened();
        let denial = room.refused("main", |room| room.revert("main", &merge, beside));
        assert!(matches!(denial, MergeDenial::EmptyPatch), "{denial:?}");
        let again = room.pick("main", &merge, beside, CherryPickOptions::default());
        assert!(
            matches!(again, Ok(PatchOutcome::AlreadyApplied)),
            "{again:?}"
        );
        assert_eq!(balances(&room), (5, 7));
    });
}
