//! A home reopened with other closures decides by them every transition
//! that writes a commit: commits, three-way merges, cherry-picks and
//! reverts. A fast-forward, undo and redo move only onto commits already
//! decided, exactly as they do for declared rules.

use worth_query_host::{Home, Session, MAIN};
use worth_query_open::RamDisk;

use super::{
    foreign, heavy, item, lot, open, put, reopen, stock, Lots, StockOp, KIND_A, KIND_B, LENIENT,
    STRICT,
};

/// Opens `disk` fresh under [`LENIENT`], runs `before`, closes it, and
/// reopens it cold under [`STRICT`].
fn tightened<T>(
    disk: &RamDisk,
    before: impl FnOnce(&Session<Lots>) -> T,
) -> (Home<Lots>, Session<Lots>, T) {
    let (home, session) = open(disk, LENIENT);
    let value = before(&session);
    shut(home, session);
    let (home, session) = reopen(disk, STRICT);
    (home, session, value)
}

fn shut(home: Home<Lots>, session: Session<Lots>) {
    drop(session);
    home.close().unwrap();
}

fn head(session: &Session<Lots>) -> worth_query_host::CommitId {
    session.pin().unwrap().commit()
}

#[test]
fn a_cold_reopen_decides_commits_by_the_closures_it_binds() {
    let disk = RamDisk::new();
    let (home, strict, lot) = tightened(&disk, |session| {
        let lot = lot(session);
        put(session, lot, item(1, KIND_B, 1)).unwrap();
        put(session, lot, item(2, KIND_A, 500)).unwrap();
        lot
    });
    foreign(put(&strict, lot, item(3, KIND_B, 0)));
    heavy(put(&strict, lot, item(3, KIND_A, 1)));
    let other = super::lot(&strict);
    put(&strict, other, item(1, KIND_A, 100)).unwrap();
    shut(home, strict);
    let (_home, lenient) = reopen(&disk, LENIENT);
    put(&lenient, lot, item(3, KIND_B, 1)).unwrap();
}

/// A fast-forward moves the target onto commits already decided under the
/// same declared rule set, as it does for a declared rule whose check
/// changed under the same declaration: the set's digest covers what each
/// rule declares, never the closure or function deciding it. The next
/// write is decided by the reopened closures.
#[test]
fn a_fast_forward_lands_decided_commits_and_the_reopened_closures_decide_the_next_write() {
    let disk = RamDisk::new();
    let (_home, strict, (lot, feature, landed)) = tightened(&disk, |session| {
        let lot = lot(session);
        let feature = session.branches().create("feature").unwrap();
        session.branches().switch(feature).unwrap();
        let (_, landed) = put(session, lot, item(1, KIND_B, 1)).unwrap();
        session.branches().switch(MAIN).unwrap();
        (lot, feature, landed)
    });
    (strict.branches())
        .merge_branch(feature, None, None)
        .unwrap();
    assert_eq!(head(&strict), landed, "the target fast-forwarded");
    foreign(put(&strict, lot, item(2, KIND_B, 1)));
}

#[test]
fn a_three_way_merge_is_decided_by_the_reopened_closures() {
    let disk = RamDisk::new();
    let (home, strict, feature) = tightened(&disk, |session| {
        let lot = lot(session);
        let feature = session.branches().create("feature").unwrap();
        session.branches().switch(feature).unwrap();
        put(session, lot, item(1, KIND_A, 60)).unwrap();
        session.branches().switch(MAIN).unwrap();
        put(session, lot, item(2, KIND_A, 60)).unwrap();
        feature
    });
    let before = head(&strict);
    heavy((strict.branches()).merge_branch(feature, None, None));
    assert_eq!(head(&strict), before, "nothing landed");
    shut(home, strict);
    let (_home, lenient) = reopen(&disk, LENIENT);
    (lenient.branches())
        .merge_branch(feature, None, None)
        .unwrap();
}

#[test]
fn a_cherry_pick_is_decided_by_the_reopened_closures() {
    let disk = RamDisk::new();
    let (_home, strict, picked) = tightened(&disk, |session| {
        let lot = lot(session);
        let feature = session.branches().create("feature").unwrap();
        session.branches().switch(feature).unwrap();
        let (_, picked) = put(session, lot, item(1, KIND_B, 1)).unwrap();
        session.branches().switch(MAIN).unwrap();
        picked
    });
    let before = head(&strict);
    foreign(strict.branches().cherry_pick(picked));
    assert_eq!(head(&strict), before, "nothing landed");
}

#[test]
fn a_revert_is_decided_by_the_reopened_closures() {
    let disk = RamDisk::new();
    let (_home, strict, lighter) = tightened(&disk, |session| {
        let lot = lot(session);
        let (heaviest, _) = put(session, lot, item(1, KIND_A, 90)).unwrap();
        let (_, lighter) = stock(
            session,
            StockOp::SetItemWeight {
                item: heaviest,
                weight: 20,
            },
        )
        .unwrap();
        put(session, lot, item(2, KIND_A, 50)).unwrap();
        lighter
    });
    let before = head(&strict);
    heavy(strict.branches().revert_commit(lighter));
    assert_eq!(head(&strict), before, "nothing landed");
}

#[test]
fn undo_and_redo_move_between_decided_commits_without_deciding_again() {
    let disk = RamDisk::new();
    let (_home, strict, (stocked, removed)) = tightened(&disk, |session| {
        let lot = lot(session);
        let (foreign, stocked) = put(session, lot, item(1, KIND_B, 1)).unwrap();
        let (_, removed) = stock(session, StockOp::DeleteItem { item: foreign }).unwrap();
        (stocked, removed)
    });
    assert_eq!(head(&strict), removed);
    strict
        .history()
        .undo(&strict.branch_head().unwrap())
        .unwrap();
    assert_eq!(head(&strict), stocked);
    strict
        .history()
        .redo(&strict.branch_head().unwrap())
        .unwrap();
    assert_eq!(head(&strict), removed);
}
