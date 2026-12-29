//! A memo row retires only as it was judged: whatever saves it again in the
//! meantime keeps it, and an excess another step retired is retired once. A
//! reader still holding the row finds a miss.

use std::cell::Cell;
use std::sync::Arc;
use std::thread::spawn;

use worth_home::Home;
use worth_id::{CommitId, EntityId, SchemaAspectId};
use worth_relational::{MemoStanding, MemoSweepLimits, StoredCell, MAIN};
use worth_store::{RamDisk, ReclaimLimits};
use worth_value::{InlineBytes, Value};

use super::fixture::{clock, config, home, open, principal, schema};
use super::gates::{Gate, Gated, GatedMedia};

const OUTPUT: SchemaAspectId = SchemaAspectId::new(1);
const LIMITS: MemoSweepLimits = MemoSweepLimits::new(8, 0);

/// While no commit is read, a row naming one is not known to be stale.
const USABLE: MemoStanding = MemoStanding::Computed {
    branch: MAIN,
    at: CommitId::from_bytes([0; 32]),
};

fn save(home: &Home, slot: EntityId, output: i64) {
    home.memo_put(slot, OUTPUT, Some(vec![Value::Int(output)]))
        .unwrap();
}

#[test]
fn a_row_saved_again_after_it_was_judged_outlives_the_retirement() {
    let home = home();
    let (kept, retired) = (principal(1), principal(2));
    save(&home, kept, 1);
    save(&home, retired, 2);
    let (outcome, step) = home
        .retire_memos(None, LIMITS, u64::MAX, |row| {
            if row.field(0) == Some(&Value::Int(1)) {
                save(&home, kept, 10);
            }
            MemoStanding::Superseded
        })
        .unwrap();
    assert_eq!((outcome.rows, step.examined()), (1, 2));
    let held = |slot| home.memo(slot, OUTPUT, |_| true).unwrap();
    assert_eq!(held(kept), Some(vec![Value::Int(10)]));
    assert_eq!(held(retired), None);
}

#[test]
fn steps_judging_the_same_rows_at_once_retire_an_excess_once() {
    let home = home();
    let rows = [principal(1), principal(2), principal(3)];
    // The second row is the oldest; a home of two has one to retire.
    for slot in [rows[1], rows[0], rows[2]] {
        save(&home, slot, 0);
    }
    let sweep = |rows, judging: &dyn Fn()| {
        let limits = MemoSweepLimits::new(rows, 0);
        let judged = |_: &StoredCell| {
            judging();
            USABLE
        };
        home.retire_memos(None, limits, 2, judged).unwrap().0
    };
    let within = Cell::new(None);
    let short = sweep(1, &|| within.set(Some(sweep(2, &|| ()))));
    let long = within.take().unwrap();
    assert_eq!((long.rows, long.excess), (1, 0));
    assert_eq!((short.rows, short.excess), (0, 0));
    let held = rows.map(|slot| home.memo(slot, OUTPUT, |_| true).unwrap().is_some());
    assert_eq!(held, [true, false, true]);
}

#[test]
fn a_step_ages_its_share_of_what_the_stale_rows_leave_in_excess() {
    let home = home();
    for slot in 1..=16 {
        save(&home, principal(slot), i64::from(slot <= 4));
    }
    let (retired, _) = home
        .retire_memos(None, LIMITS, 10, |row| match row.field(0) {
            Some(Value::Int(1)) => MemoStanding::Superseded,
            _ => USABLE,
        })
        .unwrap();
    // Four stale rows leave twelve, two over: a third of them age one.
    assert_eq!((retired.rows, retired.excess), (5, 1));
}

#[test]
fn a_reader_that_loses_its_output_to_reclamation_midway_finds_a_miss() {
    let disk = RamDisk::new();
    let slot = principal(1);
    let spilled = |byte: u8| Value::Bytes(InlineBytes::try_new(vec![byte; 20 << 10]).unwrap());
    let home = open(&disk, schema(), &clock());
    home.memo_put(slot, OUTPUT, Some(vec![spilled(1), spilled(2)]))
        .unwrap();
    home.close().unwrap();
    drop(home);

    let gate = Arc::new(Gate::default());
    let media = GatedMedia::new(&disk, Gated::BlobRead, &gate);
    let home = Home::open_shared(media, schema(), config(&clock()))
        .unwrap()
        .0;
    gate.arm();
    let other = home.clone();
    let reader = spawn(move || other.memo(slot, OUTPUT, |_| true));
    gate.await_parked();
    let (retired, _) = home
        .retire_memos(None, LIMITS, 0, |_| MemoStanding::Superseded)
        .unwrap();
    let reclaimed = home.reclaim_blobs(ReclaimLimits::UNBOUNDED).unwrap().report;
    gate.release();
    // The field being read is pinned; the one after it is not.
    assert_eq!((retired.rows, reclaimed.objects_removed), (1, 1));
    assert_eq!(reader.join().unwrap().unwrap(), None);
}
