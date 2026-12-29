//! A move selects the destination's rows. Check parts reads separately from
//! the producers that run on the first subsequent edit.

use std::sync::atomic::Ordering;
use std::sync::Arc;

use cad_graph_court::{reader, READER};
use worth_home::{ForkNote, MergeOptions};
use worth_relational::{DurabilityPolicy, MAIN};
use worth_store::RamDisk;
use worth_value::Value;

use super::super::excel_derived::{
    cell, chase, edit, home, int, int_of, on_sheet, sheet, shown, Calls, FLAG, FORMULA, RESULT,
    STAGE, STAGED, TARGET, UPSTREAM, VALUE,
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
        cold.undo(&cold.expected_head(MAIN).unwrap(), None).unwrap();
        assert_eq!(shown(&cold, formula, FLAG), value);
    }
    for value in 1..=10 {
        cold.expected_head(MAIN)
            .and_then(|head| cold.redo(&head, &head, None))
            .unwrap();
        assert_eq!(shown(&cold, formula, FLAG), value);
    }
    assert_eq!(loads.load(Ordering::SeqCst), 0);
    assert_eq!(calls.load(Ordering::SeqCst), 0);

    edit(&cold, |tx| tx.put(cell, VALUE, int(-5)));
    let loaded = loads.load(Ordering::SeqCst);
    assert!(loaded > 0 && loaded < pages.slots.len());
    assert_eq!(calls.load(Ordering::SeqCst), 1);
    assert_eq!(shown(&cold, formula, RESULT), -5);
    cold.undo(&cold.expected_head(MAIN).unwrap(), None).unwrap();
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
            .fork(MAIN, DurabilityPolicy::PowerLossDurable, ForkNote::None)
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
        assert_eq!(loads.load(Ordering::SeqCst), 0, "{values:?}");
        assert_eq!(calls.load(Ordering::SeqCst), 0);
        assert_eq!(shown(&cold, formula, FLAG), 3);
        assert_eq!(
            shown(&cold, formula, RESULT),
            values.last().copied().unwrap_or(1)
        );
        if let Some(&value) = values.last() {
            // Fast-forward adopts the source branch's already-settled cold parts.
            edit(&cold, |tx| tx.put(formula, FLAG, int(4)));
            assert_eq!(calls.load(Ordering::SeqCst), 0);
            assert_eq!(shown(&cold, formula, RESULT), value);
        }
        // A watched write still recomputes only the one affected target.
        edit(&cold, |tx| tx.put(cell, VALUE, int(9)));
        assert_eq!(shown(&cold, formula, RESULT), 9);
        assert_eq!(calls.load(Ordering::SeqCst), 1);
    }
}

#[test]
fn fast_forward_of_a_bundle_stamp_alone_settles_only_the_cluster_scan() {
    let disk = RamDisk::new();
    let (scans, points) = (Calls::default(), Calls::default());
    let schema = sheet(
        (&scans, |reads, _| {
            let mut sum = 0;
            reads.scan_cluster(1, VALUE, |_, fields| {
                if let Some(Value::Int(n)) = fields.first() {
                    sum += n;
                }
            })?;
            Ok(sum)
        }),
        Some((&points, |reads, stage| {
            let Some(formula) = reads.follow(stage, UPSTREAM, 0)? else {
                return Ok(0);
            };
            Ok(int_of(reads.get(formula, TARGET)?))
        })),
    );
    let first = home(schema.clone(), &disk);
    let ((input, formula, stage), _) = first
        .act(MAIN, |tx| {
            reader(tx)?;
            let input = cell(tx, 1, 7)?;
            let formula = on_sheet(tx, FORMULA, 1)?;
            tx.put(formula, TARGET, int(42))?;
            let stage = on_sheet(tx, STAGE, 1)?;
            tx.put(stage, UPSTREAM, vec![Value::Entity(formula)])?;
            Ok((input, formula, stage))
        })
        .unwrap();
    let fork = first
        .fork(MAIN, DurabilityPolicy::PowerLossDurable, ForkNote::None)
        .unwrap();
    // Only the formula bundle's newest stamp differs. Even its TARGET
    // atom, read by the bystander, retains its original stamp.
    first.act(fork, |tx| tx.put(formula, FLAG, int(1))).unwrap();
    first.act(fork, |tx| tx.remove(formula, FLAG)).unwrap();
    first.checkpoint().unwrap();
    drop(first);

    scans.store(0, Ordering::SeqCst);
    points.store(0, Ordering::SeqCst);
    let cold = home(schema, &disk);
    let before = cold.view(MAIN, READER, None).unwrap();
    let moved = cold
        .merge_branch(MAIN, fork, &MergeOptions::default(), None)
        .unwrap();
    assert_eq!(moved.commit(), Some(cold.branch(fork).unwrap().head()));
    let after = cold.view(MAIN, READER, None).unwrap();
    assert!(after.diff_from(&before).unwrap().is_empty());
    assert_eq!(scans.load(Ordering::SeqCst), 0);
    edit(&cold, |tx| tx.put(input, VALUE, int(11)));
    assert_eq!(
        points.load(Ordering::SeqCst),
        0,
        "rebuilt an unchanged point reader"
    );
    assert_eq!(scans.load(Ordering::SeqCst), 1);
    assert_eq!(shown(&cold, formula, RESULT), 11);
    assert_eq!(shown(&cold, stage, STAGED), 42);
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
            cold.undo(&cold.expected_head(MAIN).unwrap(), None).unwrap();
        } else {
            cold.expected_head(MAIN)
                .and_then(|head| cold.redo(&head, &head, None))
                .unwrap();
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
