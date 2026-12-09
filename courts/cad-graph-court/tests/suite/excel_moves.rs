//! Derived outputs stay exact when a commit is rebased onto a head that
//! moved under it, stay cheap when a branch is undone past a checkpoint
//! that let its retained graphs go, and are checkpointed by the targets
//! that changed, sharing every other page.

use std::sync::atomic::Ordering;

use cad_graph_court::{reader, SCOPE};
use worth_id::EntityId;
use worth_relational::{CommitOutcome, ConflictReason, DurabilityPolicy, Error, Home, MAIN};
use worth_store::RamDisk;
use worth_value::Value;

use super::excel_derived::{
    cell, chase, home, int, sheet, shown, Calls, FORMULA, RESULT, TARGET, VALUE,
};

#[test]
fn a_commit_racing_a_formula_retargeted_at_the_cell_it_writes_never_publishes_a_stale_result() {
    let calls = Calls::default();
    let home = home(sheet((&calls, chase), None), &RamDisk::new());
    let ((formula, x), _) = home
        .act(MAIN, |tx| {
            reader(tx)?;
            let (x, y) = (cell(tx, 1, 1)?, cell(tx, 2, 7)?);
            let formula = tx.create(FORMULA, 3, SCOPE)?;
            tx.put(formula, TARGET, vec![Value::Entity(y)])?;
            Ok((formula, x))
        })
        .unwrap();
    assert_eq!(shown(&home, formula, RESULT), 7);

    let mut slow = home.begin(MAIN).unwrap();
    slow.put(x, VALUE, int(20)).unwrap();
    home.act(MAIN, |tx| tx.put(formula, TARGET, vec![Value::Entity(x)]))
        .unwrap();
    assert_eq!(shown(&home, formula, RESULT), 1, "the formula now reads X");
    assert!(
        matches!(
            home.commit(slow),
            CommitOutcome::ProvenNoEffect(Error::Conflict(ConflictReason::ReadSetChanged))
        ),
        "a rebase that leaves the retargeted formula unsettled is refused"
    );
    assert_eq!(
        shown(&home, formula, RESULT),
        1,
        "nothing stale was published"
    );
    home.act(MAIN, |tx| tx.put(x, VALUE, int(20))).unwrap();
    assert_eq!(shown(&home, formula, RESULT), 20);
}

#[test]
fn an_undo_past_a_checkpoint_then_one_edit_evaluates_only_the_formula_it_touches() {
    const FORMULAS: usize = 50;
    let calls = Calls::default();
    let home = home(sheet((&calls, chase), None), &RamDisk::new());
    let cells = formulas(&home, FORMULAS);
    let ((x, formula), (_, last)) = (cells[0], cells[FORMULAS - 1]);
    home.act(MAIN, |tx| tx.put(x, VALUE, int(100))).unwrap();
    assert_eq!(shown(&home, formula, RESULT), 100);
    home.checkpoint().unwrap();
    home.undo(MAIN).unwrap();
    assert_eq!(shown(&home, formula, RESULT), 1, "the undo restored X");
    calls.store(0, Ordering::SeqCst);

    let (_, receipt) = home.act(MAIN, |tx| tx.put(x, VALUE, int(5))).unwrap();
    println!("undo past a checkpoint, one edit: {:?}", receipt.derived());
    assert_eq!(
        receipt.derived().evaluated,
        1,
        "the undo rebuilt every formula"
    );
    assert_eq!(calls.load(Ordering::SeqCst), 1);
    assert_eq!(shown(&home, formula, RESULT), 5);
    assert_eq!(shown(&home, last, RESULT), FORMULAS as i64);
}

/// `count` cells valued `1..=count`, each with a formula pointing at it.
fn formulas(home: &Home, count: usize) -> Vec<(EntityId, EntityId)> {
    home.act(MAIN, |tx| {
        reader(tx)?;
        let mut cells = Vec::with_capacity(count);
        for at in 0..count {
            let target = cell(tx, 1, at as i64 + 1)?;
            let formula = tx.create(FORMULA, 3, SCOPE)?;
            tx.put(formula, TARGET, vec![Value::Entity(target)])?;
            cells.push((target, formula));
        }
        Ok(cells)
    })
    .unwrap()
    .0
}

#[test]
fn a_checkpoint_after_one_edit_and_a_fork_rewrite_only_the_pages_of_the_targets_they_changed() {
    const FORMULAS: usize = 2_000;
    let calls = Calls::default();
    let home = home(sheet((&calls, chase), None), &RamDisk::new());
    let cells = formulas(&home, FORMULAS);
    let persisted = || home.tree_persists().unwrap();
    home.checkpoint().unwrap();
    let first = persisted();

    home.act(MAIN, |tx| tx.put(cells[7].0, VALUE, int(70)))
        .unwrap();
    home.checkpoint().unwrap();
    let edited = persisted() - first;

    let fork = home.fork(MAIN, DurabilityPolicy::PowerLossDurable).unwrap();
    home.act(fork, |tx| tx.put(cells[900].0, VALUE, int(9)))
        .unwrap();
    let before = persisted();
    home.checkpoint().unwrap();
    let forked = persisted() - before;
    println!(
        "checkpoint pages: first {first}, after one edit {edited}, after a fork's edit {forked}"
    );
    assert!(
        edited * 20 < first,
        "one edit rewrote {edited} of {first} pages"
    );
    assert!(
        forked * 20 < first,
        "a fork's edit rewrote {forked} of {first} pages"
    );

    calls.store(0, Ordering::SeqCst);
    home.act(MAIN, |tx| tx.put(cells[3].0, VALUE, int(30)))
        .unwrap();
    assert_eq!(
        calls.load(Ordering::SeqCst),
        1,
        "the head stood on its pages"
    );
    assert_eq!(shown(&home, cells[3].1, RESULT), 30);
    assert_eq!(shown(&home, cells[7].1, RESULT), 70);
}
