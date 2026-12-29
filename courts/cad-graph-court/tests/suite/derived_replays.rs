//! Derived outputs stay exact across history moves over a commit rebased
//! onto a head that moved under it. The rebased commit's rows hold outputs
//! settled on the head it began on, while the moved head's graph still
//! holds the values it computed before: a later settlement whose output
//! recomputes equal to the graph's must still rewrite the row it shows.

use cad_graph_court::reader;
use worth_home::{CommitOutcome, ForkNote, Home, ReplayActor};
use worth_id::EntityId;
use worth_relational::{DurabilityPolicy, MAIN};
use worth_store::RamDisk;
use worth_value::Value;

use super::excel_derived::{
    cell, chase, home, int, on_sheet, sheet, shown, Calls, FORMULA, RESULT, TARGET, VALUE,
};

/// Cells `a = 1`, `b = 2`, an unrelated `z = 0`, and a formula on `a`.
fn sheet_home() -> (Home, [EntityId; 4]) {
    let calls = Calls::default();
    let home = home(sheet((&calls, chase), None), &RamDisk::new());
    let (cells, _) = home
        .act(MAIN, |tx| {
            reader(tx)?;
            let (a, b, z) = (cell(tx, 1, 1)?, cell(tx, 1, 2)?, cell(tx, 4, 0)?);
            let formula = on_sheet(tx, FORMULA, 1)?;
            tx.put(formula, TARGET, vec![Value::Entity(a)])?;
            Ok([formula, a, b, z])
        })
        .unwrap();
    (home, cells)
}

#[test]
fn reverting_a_rebased_commit_restores_the_output_it_changed() {
    let (home, [formula, a, _, z]) = sheet_home();
    let mut slow = home.begin(MAIN, None).unwrap();
    slow.put(a, VALUE, int(20)).unwrap();
    home.act(MAIN, |tx| tx.put(z, VALUE, int(5))).unwrap();
    let CommitOutcome::Committed(rebased) = home.commit(slow) else {
        panic!("a commit disjoint from the moved head rebases")
    };
    assert_eq!(shown(&home, formula, RESULT), 20);
    home.revert_commit(MAIN, rebased.commit().unwrap(), ReplayActor::System, None)
        .unwrap();
    assert_eq!(shown(&home, a, VALUE), 1, "the revert restored A");
    assert_eq!(shown(&home, formula, RESULT), 1, "the output follows A");
}

#[test]
fn a_rebased_retarget_undone_redone_then_edited_shows_the_new_target() {
    let (home, [formula, a, b, z]) = sheet_home();
    let mut retarget = home.begin(MAIN, None).unwrap();
    retarget
        .put(formula, TARGET, vec![Value::Entity(b)])
        .unwrap();
    home.act(MAIN, |tx| tx.put(z, VALUE, int(5))).unwrap();
    assert!(home.commit(retarget).is_committed());
    assert_eq!(shown(&home, formula, RESULT), 2);
    home.undo(&home.expected_head(MAIN).unwrap(), None).unwrap();
    assert_eq!(shown(&home, formula, RESULT), 1);
    home.expected_head(MAIN)
        .and_then(|head| home.redo(&head, &head, None))
        .unwrap();
    assert_eq!(shown(&home, formula, RESULT), 2);
    home.act(MAIN, |tx| tx.put(b, VALUE, int(1))).unwrap();
    assert_eq!(shown(&home, formula, RESULT), 1, "the formula reads B");
    assert_eq!(shown(&home, a, VALUE), 1);
}

#[test]
fn cherry_picking_onto_a_rebased_head_rewrites_the_output_it_restores() {
    let (home, [formula, a, _, z]) = sheet_home();
    let mut slow = home.begin(MAIN, None).unwrap();
    slow.put(a, VALUE, int(20)).unwrap();
    home.act(MAIN, |tx| tx.put(z, VALUE, int(5))).unwrap();
    assert!(home.commit(slow).is_committed());
    let fork = home
        .fork(MAIN, DurabilityPolicy::PowerLossDurable, ForkNote::None)
        .unwrap();
    let (_, restore) = home.act(fork, |tx| tx.put(a, VALUE, int(1))).unwrap();
    home.cherry_pick(MAIN, restore.commit().unwrap(), ReplayActor::System, None)
        .unwrap();
    assert_eq!(shown(&home, a, VALUE), 1, "the pick restored A");
    assert_eq!(shown(&home, formula, RESULT), 1, "the output follows A");
}
