//! What an audience's versions hold is bounded for any schema. No home shows
//! how many cells that is, so this exercises the versions themselves.
#[expect(dead_code, reason = "relations are followed in the tests over a home")]
#[path = "../../../src/memo/versions.rs"]
mod versions;

use versions::{Cell, Changes, Versions};
use worth_id::{CommitId, EntityId, SchemaAspectId, TableId};

const FITTING: usize = 524_288;
const GRANT: usize = 8_192;

fn commit(at: u32) -> CommitId {
    let mut bytes = [0; 32];
    bytes[..4].copy_from_slice(&at.to_le_bytes());
    CommitId::from_bytes(bytes)
}

fn row(table: u32, slot: u64) -> EntityId {
    EntityId::new(TableId::new(table), slot, 0)
}

/// The inserts of `slots` into `table`, whose rows have `aspects` aspects
/// that no other table has.
fn inserted(table: u32, slots: std::ops::Range<u64>, aspects: u32) -> Changes {
    let mut changes = Changes::default();
    for slot in slots {
        for aspect in 0..aspects {
            let aspect = SchemaAspectId::new(table * 1_000 + aspect);
            changes.field(row(table, slot), aspect);
        }
    }
    changes
}

#[test]
fn columns_count_toward_the_grant_of_their_own_table() {
    let mut followed = Versions::fresh(commit(0));
    // 16 cells a row, and the columns again with each run, fill the history.
    for (at, slots) in [(1, 1..16_251), (2, 16_251..32_501), (3, 32_501..32_767)] {
        followed = followed.advanced(commit(at), &inserted(1, slots, 15));
    }
    let held = followed.held();
    assert!((FITTING - 16..=FITTING).contains(&held), "{held} cells");
    let untouched = [
        (Cell::Row(row(1, 0)), commit(0)),
        (Cell::Row(row(1, 1)), commit(1)),
        (Cell::Row(row(1, 32_766)), commit(3)),
    ];
    // Forty wide tables, each within a grant with its 256 schema cells, or
    // just past one.
    for (rows, granted) in [(31, true), (32, false)] {
        let mut followed = followed.advanced(commit(4), &Changes::default());
        for table in 2..42 {
            followed = followed.advanced(commit(3 + table), &inserted(table, 1..rows + 1, 255));
            let tables = usize::try_from(table).unwrap();
            assert!(
                followed.held() <= FITTING + GRANT * tables,
                "{} cells over {tables} tables of {rows} new rows",
                followed.held()
            );
            for (cell, version) in untouched {
                assert_eq!(followed.cell(cell), version, "table 1 did not change");
            }
        }
        // A granted table still tells its new rows from the older ones.
        let older = [2, 41].map(|table| followed.cell(Cell::Row(row(table, 0))));
        let moved = [5, 44].map(commit);
        assert_eq!(older, if granted { [commit(0); 2] } else { moved });
        let newer = [2, 41].map(|table| followed.cell(Cell::Row(row(table, 1))));
        assert_eq!(newer, moved);
    }
}
