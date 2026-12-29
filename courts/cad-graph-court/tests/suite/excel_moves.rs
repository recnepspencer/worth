//! Derived outputs stay exact when a commit is rebased onto a head that
//! moved under it, stay cheap when a branch is undone past a checkpoint
//! that let its retained graphs go, and are checkpointed by the targets
//! that changed, sharing every other page.

use std::sync::atomic::Ordering;

use cad_graph_court::reader;
use worth_home::{CommitOutcome, ForkNote, Home};
use worth_id::EntityId;
use worth_relational::{ConflictReason, DerivedReads, DurabilityPolicy, Error, Unproduced, MAIN};
use worth_store::RamDisk;
use worth_value::Value;

use super::excel_derived::{
    cell, chase, home, int, on_sheet, sheet, shown, Calls, FORMULA, RESULT, TARGET, VALUE,
};

#[test]
fn a_commit_racing_a_formula_retargeted_at_the_cell_it_writes_never_publishes_a_stale_result() {
    let calls = Calls::default();
    let home = home(sheet((&calls, chase), None), &RamDisk::new());
    let ((formula, x), _) = home
        .act(MAIN, |tx| {
            reader(tx)?;
            let (x, y) = (cell(tx, 1, 1)?, cell(tx, 1, 7)?);
            let formula = on_sheet(tx, FORMULA, 1)?;
            tx.put(formula, TARGET, vec![Value::Entity(y)])?;
            Ok((formula, x))
        })
        .unwrap();
    assert_eq!(shown(&home, formula, RESULT), 7);

    let mut slow = home.begin(MAIN, None).unwrap();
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
    home.undo(&home.expected_head(MAIN).unwrap(), None).unwrap();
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
pub(super) fn formulas(home: &Home, count: usize) -> Vec<(EntityId, EntityId)> {
    home.act(MAIN, |tx| {
        reader(tx)?;
        let mut cells = Vec::with_capacity(count);
        for at in 0..count {
            let target = cell(tx, 1, at as i64 + 1)?;
            let formula = on_sheet(tx, FORMULA, 1)?;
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

    let fork = home
        .fork(MAIN, DurabilityPolicy::PowerLossDurable, ForkNote::None)
        .unwrap();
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

fn refused(outcome: CommitOutcome) -> bool {
    matches!(outcome, CommitOutcome::ProvenNoEffect(Error::Conflict(_)))
}

#[test]
fn a_commit_rebased_onto_a_head_an_earlier_rebase_left_unsettled_is_refused() {
    let calls = Calls::default();
    let home = home(sheet((&calls, chase), None), &RamDisk::new());
    let ((formula, x, z), _) = home
        .act(MAIN, |tx| {
            reader(tx)?;
            let (x, y, z) = (cell(tx, 1, 1)?, cell(tx, 1, 7)?, cell(tx, 4, 0)?);
            let formula = on_sheet(tx, FORMULA, 1)?;
            tx.put(formula, TARGET, vec![Value::Entity(y)])?;
            Ok((formula, x, z))
        })
        .unwrap();
    let mut unrelated = home.begin(MAIN, None).unwrap();
    unrelated.put(z, VALUE, int(1)).unwrap();
    let mut repoint = home.begin(MAIN, None).unwrap();
    repoint
        .put(formula, TARGET, vec![Value::Entity(x)])
        .unwrap();
    let mut slow = home.begin(MAIN, None).unwrap();
    slow.put(x, VALUE, int(20)).unwrap();

    assert!(matches!(
        home.commit(unrelated),
        CommitOutcome::Committed(_)
    ));
    assert!(matches!(home.commit(repoint), CommitOutcome::Committed(_)));
    assert_eq!(
        shown(&home, formula, RESULT),
        1,
        "the rebased repoint reads X"
    );
    assert!(
        refused(home.commit(slow)),
        "a head a rebase left unsettled cannot hold a second rebase"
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
fn a_formula_an_undo_left_unsettled_fences_its_reads_in_the_commit_that_settles_it() {
    let calls = Calls::default();
    let disk = RamDisk::new();
    let first = home(sheet((&calls, chase), None), &disk);
    let ((formula, a, b, c), _) = first
        .act(MAIN, |tx| {
            reader(tx)?;
            let (a, b, c) = (cell(tx, 1, 1)?, cell(tx, 1, 1)?, cell(tx, 4, 0)?);
            let formula = on_sheet(tx, FORMULA, 1)?;
            tx.put(formula, TARGET, vec![Value::Entity(a)])?;
            Ok((formula, a, b, c))
        })
        .unwrap();
    first.act(MAIN, |tx| tx.put(a, VALUE, int(2))).unwrap();
    assert_eq!(shown(&first, formula, RESULT), 2);
    first.checkpoint().unwrap();
    first
        .undo(&first.expected_head(MAIN).unwrap(), None)
        .unwrap();
    assert_eq!(shown(&first, formula, RESULT), 1);

    let mut edit = first.begin(MAIN, None).unwrap();
    edit.put(a, VALUE, int(50)).unwrap();
    let mut repoint = first.begin(MAIN, None).unwrap();
    repoint
        .put(formula, TARGET, vec![Value::Entity(b)])
        .unwrap();
    assert!(matches!(first.commit(repoint), CommitOutcome::Committed(_)));
    assert_eq!(shown(&first, formula, RESULT), 1, "the formula now reads B");
    assert!(
        refused(first.commit(edit)),
        "the edit settled the formula through a target the repoint changed"
    );
    assert_eq!(
        shown(&first, formula, RESULT),
        1,
        "nothing stale was published"
    );
    assert_eq!(shown(&first, a, VALUE), 1);

    first.act(MAIN, |tx| tx.put(c, VALUE, int(3))).unwrap();
    first.checkpoint().unwrap();
    drop(first);
    let reopened = home(sheet((&calls, chase), None), &disk);
    calls.store(0, Ordering::SeqCst);
    let (_, receipt) = reopened.act(MAIN, |tx| tx.put(c, VALUE, int(4))).unwrap();
    assert_eq!(
        receipt.derived().evaluated,
        0,
        "the formula was persisted settled"
    );
    assert_eq!(calls.load(Ordering::SeqCst), 0);
    assert_eq!(shown(&reopened, formula, RESULT), 1);
}

/// `chase`, refusing a formula that no longer exists.
fn chase_present(reads: &mut DerivedReads<'_, '_>, formula: EntityId) -> Result<i64, Unproduced> {
    if !reads.exists(formula)? {
        return Err(Unproduced::refused("the formula is gone"));
    }
    chase(reads, formula)
}

#[test]
fn deleting_an_entity_with_a_settled_output_drops_its_node_for_good() {
    let calls = Calls::default();
    let disk = RamDisk::new();
    let first = home(sheet((&calls, chase_present), None), &disk);
    let ((doomed, kept, x), _) = first
        .act(MAIN, |tx| {
            reader(tx)?;
            let x = cell(tx, 1, 5)?;
            let (doomed, kept) = (on_sheet(tx, FORMULA, 1)?, on_sheet(tx, FORMULA, 1)?);
            tx.put(doomed, TARGET, vec![Value::Entity(x)])?;
            tx.put(kept, TARGET, vec![Value::Entity(x)])?;
            Ok((doomed, kept, x))
        })
        .unwrap();
    assert_eq!(shown(&first, doomed, RESULT), 5);

    calls.store(0, Ordering::SeqCst);
    let (_, receipt) = first
        .act(MAIN, |tx| tx.delete(doomed).map(drop))
        .expect("the delete commits without settling the deleted formula");
    assert_eq!(receipt.derived().evaluated, 0);
    let (_, receipt) = first.act(MAIN, |tx| tx.put(x, VALUE, int(6))).unwrap();
    assert_eq!(
        receipt.derived().evaluated,
        1,
        "only the kept formula reads X"
    );

    first.checkpoint().unwrap();
    drop(first);
    let reopened = home(sheet((&calls, chase_present), None), &disk);
    calls.store(0, Ordering::SeqCst);
    let (_, receipt) = reopened.act(MAIN, |tx| tx.put(x, VALUE, int(7))).unwrap();
    assert_eq!(
        receipt.derived().evaluated,
        1,
        "no node of the deleted formula came back"
    );
    assert_eq!(calls.load(Ordering::SeqCst), 1);
    assert_eq!(shown(&reopened, kept, RESULT), 7);
    assert_eq!(
        shown(&reopened, doomed, RESULT),
        0,
        "the deleted formula shows nothing"
    );
}
