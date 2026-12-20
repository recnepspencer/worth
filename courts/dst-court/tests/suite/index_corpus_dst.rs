//! Indexes and a text corpus kept incrementally, against a scan, in two
//! homes that differ only in rows a tenant may not see.
//!
//! Both homes take the same inserts, rewrites, removals, scope moves,
//! deletes, grants and revocations of shared rows, some of which the tenant
//! sees and some not. Each home alone also edits hidden rows: long
//! documents of the very words the tenant ranks by, boxes and numbers where
//! it probes, in scopes it sees none of, part of or all the rest of. Each
//! home checkpoints, restarts, loses power and crashes on its own.
//!
//! After every step, in both homes and for both the tenant and an auditor
//! who reads everything, a scan discloses exactly the rows the model says
//! are visible, and every index answers what that scan alone gives: ranges,
//! boxes, intervals, keys, and BM25 scores whose document count, average
//! length and term frequencies are counted over the scan. The tenant's
//! answers are then the same in both homes, to the last bit of a score.

mod declared;
mod model;
mod oracle;
mod twin;
mod world;

use std::cell::RefCell;

use dst_court::Matrix;
use worth_id::{EntityId, HomeId, SchemaAspectId, ScopeKey, TableId};

use super::coverage::Coverage;
use super::matrix_run::run_matrix;

pub const MATRIX: Matrix = Matrix::new("index_corpus_dst", 32, 90);

const HOME: HomeId = HomeId::from_bytes([0x1C; 16]);
/// Reads every scope whole.
const AUDITOR: EntityId = EntityId::new(TableId::new(90), 1, 0);
const TENANT: EntityId = EntityId::new(TableId::new(90), 2, 0);

/// The tenant may read either whole, or lose it.
const OPEN: [ScopeKey; 2] = [
    ScopeKey::__from_raw_storage(1),
    ScopeKey::__from_raw_storage(2),
];
/// Never allowed whole: the tenant sees only the rows granted to it.
const PARTIAL: ScopeKey = ScopeKey::__from_raw_storage(3);
/// Denied to the tenant at first, and never allowed whole.
const SECRET: ScopeKey = ScopeKey::__from_raw_storage(4);
const SCOPES: [ScopeKey; 4] = [OPEN[0], OPEN[1], PARTIAL, SECRET];

const CARD: TableId = TableId::new(60);
const NUMBER: SchemaAspectId = SchemaAspectId::new(60);
const SPAN: SchemaAspectId = SchemaAspectId::new(61);
const BOX: SchemaAspectId = SchemaAspectId::new(62);
const TAGS: SchemaAspectId = SchemaAspectId::new(63);
const TEXT: SchemaAspectId = SchemaAspectId::new(64);
const ASPECTS: [SchemaAspectId; 5] = [NUMBER, SPAN, BOX, TAGS, TEXT];

#[test]
fn index_corpus_dst() {
    let coverage = RefCell::new(Coverage::default());
    run_matrix(&MATRIX, |seed, steps, trace| {
        let mut world = world::World::new(seed);
        for step in 0..steps {
            world.step(step, trace);
        }
        coverage.borrow_mut().absorb(world.coverage);
    });
    coverage.into_inner().covers(&[
        "insert",
        "rewrite",
        "removal",
        "delete",
        "a move between clusters",
        "a move within a cluster",
        "a move that shows a row",
        "a move that hides a row",
        "a grant that shows rows",
        "a grant that hides rows",
        "a hidden edit in a shared commit",
        "a hidden edit of its own",
        "a hidden row among visible ones",
        "a ranking the hidden rows would move",
        "equal scores",
        "checkpoint",
        "restart",
        "power loss",
        "a crash before the commit",
        "a crash after the commit",
    ]);
}
