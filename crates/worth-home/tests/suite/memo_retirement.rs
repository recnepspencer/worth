//! A memo row retires only as it was judged: whatever saves it again in the
//! meantime keeps it. A reader still holding the row finds a miss.

use std::sync::Arc;
use std::thread::spawn;

use worth_home::Home;
use worth_id::{EntityId, SchemaAspectId};
use worth_relational::{MemoStanding, MemoSweepLimits};
use worth_store::{RamDisk, ReclaimLimits};
use worth_value::{InlineBytes, Value};

use super::fixture::{clock, config, home, open, principal, schema};
use super::gates::{Gate, Gated, GatedMedia};

const OUTPUT: SchemaAspectId = SchemaAspectId::new(1);
const LIMITS: MemoSweepLimits = MemoSweepLimits::new(8, 0);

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
    let (rows, step) = home
        .retire_memos(None, LIMITS, u64::MAX, |row| {
            if row.field(0) == Some(&Value::Int(1)) {
                save(&home, kept, 10);
            }
            MemoStanding::Superseded
        })
        .unwrap();
    assert_eq!((rows, step.examined()), (1, 2));
    let held = |slot| home.memo(slot, OUTPUT).unwrap();
    assert_eq!(held(kept), Some(vec![Value::Int(10)]));
    assert_eq!(held(retired), None);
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
    let reader = spawn(move || other.memo(slot, OUTPUT));
    gate.await_parked();
    let (rows, _) = home
        .retire_memos(None, LIMITS, 0, |_| MemoStanding::Superseded)
        .unwrap();
    let reclaimed = home.reclaim_blobs(ReclaimLimits::UNBOUNDED).unwrap();
    gate.release();
    // The field being read is pinned; the one after it is not.
    assert_eq!((rows, reclaimed.objects_removed), (1, 1));
    assert_eq!(reader.join().unwrap().unwrap(), None);
}
