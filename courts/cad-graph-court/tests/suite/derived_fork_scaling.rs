//! Forking a branch whose entities each hold a settled derived output,
//! writing one input on the fork and creating one entity there — the path
//! that declares a new node on the fork's own copy of the head's graph —
//! costs the same allocations and bytes at ten times the entities.

use cad_graph_court::{allocations_during, clock, config, reader, Allocated, SCOPE};
use std::fs;
use std::path::Path;
use worth_authz::FieldPolicy;
use worth_home::{ForkNote, Home};
use worth_id::{EntityId, SchemaAspectId, TableId};
use worth_relational::{AspectDecl, DerivedDecl, DerivedOutput, DurabilityPolicy, Schema, MAIN};

use worth_store::FsMedia;
use worth_value::Value;

pub(super) const CELL: TableId = TableId::new(60);
pub(super) const VALUE: SchemaAspectId = SchemaAspectId::new(60);
pub(super) const DOUBLED: SchemaAspectId = SchemaAspectId::new(61);
/// Entities per creating commit.
const PER_COMMIT: usize = 500;

/// Cells whose `DOUBLED` output is twice their own `VALUE`.
pub(super) fn doubled() -> Schema {
    let open = [FieldPolicy::Open];
    Schema::builder()
        .table(CELL)
        .aspect(AspectDecl::fields(VALUE, CELL, &open))
        .aspect(AspectDecl::fields(DOUBLED, CELL, &open))
        .derived(DerivedDecl::tracked(DOUBLED, |reads, cell| {
            let value = match reads.get(cell, VALUE)?.as_deref() {
                Some([Value::Int(value)]) => *value,
                _ => 0,
            };
            Ok(DerivedOutput::Inline(vec![Value::Int(value * 2)]))
        }))
        .build()
        .expect("the doubled schema is valid")
}

pub(super) fn int(value: i64) -> Vec<Value> {
    vec![Value::Int(value)]
}

/// A home on files of `entities` cells on `MAIN`, every output settled
/// and live; answers it with the cell in the middle.
fn settled_home(entities: usize) -> (Home, EntityId) {
    let directory = Path::new(env!("CARGO_TARGET_TMPDIR"))
        .join("derived-fork-scaling")
        .join(entities.to_string());
    let _ = fs::remove_dir_all(&directory);
    fs::create_dir_all(&directory).unwrap();
    let media = FsMedia::open(&directory).unwrap();
    let home = Home::open(media, doubled(), config(&clock()))
        .expect("the doubled home opens")
        .0;
    home.act(MAIN, reader).unwrap();
    let mut cells = Vec::with_capacity(entities);
    for chunk in 0..entities / PER_COMMIT {
        let (made, receipt) = home
            .act(MAIN, |tx| {
                (0..PER_COMMIT)
                    .map(|at| {
                        let cell = tx.create(CELL, chunk as u64 + 1, SCOPE)?;
                        tx.put(cell, VALUE, int(at as i64))?;
                        Ok(cell)
                    })
                    .collect::<Result<Vec<_>, _>>()
            })
            .unwrap();
        assert_eq!(receipt.derived().evaluated, PER_COMMIT as u64);
        cells.extend(made);
    }
    (home, cells[cells.len() / 2])
}

/// Forks `MAIN`, writes `cell` on the fork and creates one cell there.
fn fork_write_create(home: &Home, cell: EntityId, value: i64) {
    let fork = home
        .fork(MAIN, DurabilityPolicy::PowerLossDurable, ForkNote::None)
        .unwrap();
    let (_, written) = home
        .act(fork, |tx| tx.put(cell, VALUE, int(value)))
        .unwrap();
    assert_eq!(
        written.derived().evaluated,
        1,
        "only the written cell settles"
    );
    let ((), created) = home
        .act(fork, |tx| {
            let created = tx.create(CELL, 999, SCOPE)?;
            tx.put(created, VALUE, int(value)).map(drop)
        })
        .unwrap();
    assert_eq!(created.derived().evaluated, 1, "only the new cell settles");
    assert_eq!(
        home.begin(fork, None).unwrap().get(cell, DOUBLED).unwrap(),
        Some(int(value * 2))
    );
}

/// What one fork, one write and one create allocate, after a warm-up.
fn cost(home: &Home, cell: EntityId) -> Allocated {
    fork_write_create(home, cell, -1);
    allocations_during(|| fork_write_create(home, cell, -2)).1
}

#[test]
fn a_fork_write_and_create_over_settled_outputs_cost_the_same_at_ten_times_the_entities() {
    let (small, small_cell) = settled_home(1_000);
    let (large, large_cell) = settled_home(10_000);
    let small_cost = cost(&small, small_cell);
    let large_cost = cost(&large, large_cell);
    println!(
        "derived fork + write + create: 1k entities {} allocs {} bytes; \
         10k entities {} allocs {} bytes",
        small_cost.count, small_cost.bytes, large_cost.count, large_cost.bytes
    );
    // A debug graph re-walks its whole structure after every operation
    // (worth-signal's `Graph::assert_structure`), which allocates per node;
    // the cost gates bind the optimized build, as in signal-perf-court.
    if cfg!(debug_assertions) {
        return;
    }
    assert!(
        large_cost.count * 4 <= small_cost.count * 5,
        "allocations grew with the entities: {small_cost:?} vs {large_cost:?}"
    );
    assert!(
        large_cost.bytes * 4 <= small_cost.bytes * 5,
        "bytes grew with the entities: {small_cost:?} vs {large_cost:?}"
    );
}
