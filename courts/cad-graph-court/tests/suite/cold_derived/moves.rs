//! A move selects the destination's rows. Check parts reads separately from
//! the producers that run on the first subsequent edit.

use std::sync::atomic::Ordering;
use std::sync::Arc;

use worth_relational::{no_note, DurabilityPolicy, MergeOptions, MAIN};
use worth_store::RamDisk;
use worth_value::Value;

use super::super::excel_derived::{
    chase, edit, home, int, on_sheet, sheet, shown, Calls, FLAG, FORMULA, RESULT, TARGET, VALUE,
};
use super::super::excel_moves::formulas;
use super::{parts, reopen};

#[test]
fn unrelated_undo_and_redo_keep_the_graph_cold_until_one_cell_changes() {
    let disk = RamDisk::new();
    let (calls, loads) = (Calls::default(), Calls::default());
    let first = home(sheet((&calls, chase), None), &disk);
    let (cell, formula) = formulas(&first, 1_000)[0];
    first.checkpoint().unwrap();
    drop(first);
    let pages = Arc::new(parts(&disk));
    calls.store(0, Ordering::SeqCst);
    let cold = reopen(&disk, &calls, &pages, &loads);
    for value in 1..=10 {
        edit(&cold, |tx| tx.put(formula, FLAG, int(value)));
    }
    for value in (0..10).rev() {
        cold.undo(MAIN, None).unwrap();
        assert_eq!(shown(&cold, formula, FLAG), value);
    }
    for value in 1..=10 {
        cold.redo(MAIN, None).unwrap();
        assert_eq!(shown(&cold, formula, FLAG), value);
    }
    assert_eq!(loads.load(Ordering::SeqCst), 0);
    assert_eq!(calls.load(Ordering::SeqCst), 0);

    edit(&cold, |tx| tx.put(cell, VALUE, int(-5)));
    assert_eq!(loads.load(Ordering::SeqCst), pages.slots.len());
    assert_eq!(calls.load(Ordering::SeqCst), 1);
    assert_eq!(shown(&cold, formula, RESULT), -5);
    cold.undo(MAIN, None).unwrap();
    assert_eq!(shown(&cold, formula, RESULT), 1);
}

#[test]
fn fast_forward_admits_newer_rows_and_hydrates_only_for_watched_changes() {
    // Returning to the original value still changes the watched row's stamp.
    for values in [&[][..], &[8], &[8, 1]] {
        let disk = RamDisk::new();
        let (calls, loads) = (Calls::default(), Calls::default());
        let first = home(sheet((&calls, chase), None), &disk);
        let (cell, formula) = formulas(&first, 4)[0];
        first.checkpoint().unwrap();
        drop(first);
        let pages = Arc::new(parts(&disk));
        let cold = reopen(&disk, &calls, &pages, &loads);
        let fork = cold
            .fork(MAIN, DurabilityPolicy::PowerLossDurable, no_note)
            .unwrap();
        for value in 1..=3 {
            cold.act(fork, |tx| tx.put(formula, FLAG, int(value)))
                .unwrap();
        }
        for &value in values {
            cold.act(fork, |tx| tx.put(cell, VALUE, int(value)))
                .unwrap();
        }
        // Discard the source commit's live graph. MAIN still links the
        // original parts, so only its hydration can read those pages.
        cold.checkpoint().unwrap();
        drop(cold);
        calls.store(0, Ordering::SeqCst);
        loads.store(0, Ordering::SeqCst);
        let cold = reopen(&disk, &calls, &pages, &loads);
        let moved = cold
            .merge_branch(MAIN, fork, &MergeOptions::default(), None)
            .unwrap();
        assert_eq!(moved.commit(), Some(cold.branch(fork).unwrap().head()));
        let expected = if values.is_empty() {
            0
        } else {
            pages.slots.len()
        };
        assert_eq!(loads.load(Ordering::SeqCst), expected, "{values:?}");
        assert_eq!(calls.load(Ordering::SeqCst), 0);
        assert_eq!(shown(&cold, formula, FLAG), 3);
        assert_eq!(
            shown(&cold, formula, RESULT),
            values.last().copied().unwrap_or(1)
        );
        if let Some(&value) = values.last() {
            // The move left just the watched target for the next settlement.
            edit(&cold, |tx| tx.put(formula, FLAG, int(4)));
            assert_eq!(shown(&cold, formula, RESULT), value);
        } else {
            // Hydrating at the old revision would rebuild all four targets.
            edit(&cold, |tx| tx.put(cell, VALUE, int(9)));
            assert_eq!(shown(&cold, formula, RESULT), 9);
        }
        assert_eq!(calls.load(Ordering::SeqCst), 1);
    }
}

#[test]
fn cold_undo_removes_a_target_and_cold_redo_declares_it_again() {
    let disk = RamDisk::new();
    let (calls, loads) = (Calls::default(), Calls::default());
    let first = home(sheet((&calls, chase), None), &disk);
    let (cell, original) = formulas(&first, 1)[0];
    let added = first
        .act(MAIN, |tx| {
            let formula = on_sheet(tx, FORMULA, 1)?;
            tx.put(formula, TARGET, vec![Value::Entity(cell)])?;
            Ok(formula)
        })
        .unwrap()
        .0;
    first.checkpoint().unwrap();
    drop(first);
    for undo in [true, false] {
        let pages = Arc::new(parts(&disk));
        loads.store(0, Ordering::SeqCst);
        calls.store(0, Ordering::SeqCst);
        let cold = reopen(&disk, &calls, &pages, &loads);
        assert_eq!(loads.load(Ordering::SeqCst), 0);
        if undo {
            cold.undo(MAIN, None).unwrap();
        } else {
            cold.redo(MAIN, None).unwrap();
        }
        assert_eq!(loads.load(Ordering::SeqCst), pages.slots.len());
        assert_eq!(calls.load(Ordering::SeqCst), 0);
        assert_eq!(shown(&cold, added, RESULT), if undo { 0 } else { 1 });
        if undo {
            cold.checkpoint().unwrap();
        } else {
            edit(&cold, |tx| tx.put(cell, VALUE, int(12)));
            assert_eq!(calls.load(Ordering::SeqCst), 2);
            assert_eq!(shown(&cold, original, RESULT), 12);
            assert_eq!(shown(&cold, added, RESULT), 12);
        }
    }
}
