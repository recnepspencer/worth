//! Derived outputs under every way a branch can move, against a home that
//! never settled anything incrementally. Sheets own cells; a cell's outputs
//! follow a pointer, read another output, walk links, probe an index of
//! another output from the same stage and emit rows, and the sheet totals
//! its cluster and tallies the emitted rows through their own index.
//!
//! Commits, racing commits, scope moves, deletes, forks, merges (fast
//! forward and criss-cross included), picks, reverts, reapplied merges,
//! gestures, undo, redo, kept history lines, branch deletion, checkpoints,
//! restarts and crashes run in any order. After each step the touched
//! branch's inputs alone are written into an empty home in one commit: both
//! homes must hold the same outputs, emitted rows and index answers. An
//! input some route failed to report leaves a stale output behind.
//!
//! Cells also hold boxes on two floors. One output counts the boxes of its
//! sheet that meet the cell's own, a ranked one those of earlier cells, in
//! waves that workers propose on half of the seeds, and a racing
//! transaction probes the boxes of every sheet at once.

mod boxes;
mod branches;
mod declared;
mod edits;
mod scratch;
mod world;

use std::cell::RefCell;

use dst_court::Matrix;
use worth_id::{EntityId, HomeId, SchemaAspectId, ScopeKey, TableId};

use super::coverage::Coverage;
use super::matrix_run::run_matrix;

pub const MATRIX: Matrix = Matrix::new("derived_completeness_dst", 24, 90);

const HOME: HomeId = HomeId::from_bytes([0xDC; 16]);
const SCOPES: [ScopeKey; 2] = [
    ScopeKey::__from_raw_storage(1),
    ScopeKey::__from_raw_storage(2),
];
/// Reads both scopes, so that a view lists every row.
const READER: EntityId = EntityId::new(TableId::new(90), 1, 0);

const SHEET: TableId = TableId::new(60);
const CELL: TableId = TableId::new(61);
/// Emitted by a cell.
const ITEM: TableId = TableId::new(62);
/// Emitted by a sheet.
const TALLY: TableId = TableId::new(63);

const TITLE: SchemaAspectId = SchemaAspectId::new(60);
/// A cell's sheet, its authored order in it, its number and its pointer.
const OWNER: SchemaAspectId = SchemaAspectId::new(61);
const RANK: SchemaAspectId = SchemaAspectId::new(62);
const SCORE: SchemaAspectId = SchemaAspectId::new(63);
const POINTS: SchemaAspectId = SchemaAspectId::new(64);
/// A cell's box and the floor it lies on.
const AREA: SchemaAspectId = SchemaAspectId::new(65);
const FLOOR: SchemaAspectId = SchemaAspectId::new(66);
/// Cell -> cell.
const NEAR: u32 = 64;

/// Everything written by hand, by table.
const AUTHORED: [(TableId, &[SchemaAspectId]); 2] = [
    (SHEET, &[TITLE]),
    (CELL, &[OWNER, RANK, SCORE, POINTS, AREA, FLOOR]),
];

#[test]
fn derived_completeness_dst() {
    let coverage = RefCell::new(Coverage::default());
    run_matrix(&MATRIX, |seed, steps, trace| {
        let mut world = world::World::new(seed);
        for step in 0..steps {
            world.step(step, trace);
        }
        coverage.borrow_mut().absorb(world.coverage);
    });
    coverage.into_inner().covers(&[
        "commit",
        "rebased commit",
        "racing commit refused",
        "race with a new reader refused",
        "scope moved",
        "fast-forward",
        "three-way merge",
        "criss-cross merge",
        "merge settled by choices",
        "pick",
        "revert",
        "merge reapplied",
        "gesture adopted",
        "undo",
        "undo keeping its line",
        "redo",
        "branch deleted",
        "checkpoint",
        "restart",
        "power loss",
        "crash under a step",
        "emitted rows",
        "an output reached through another",
        "a probe of the same stage",
        "a box met another",
        "a box met an earlier one",
        "a cell changed owner",
        "a probe of the whole index stood",
        "a probe of the whole index refused",
    ]);
}
