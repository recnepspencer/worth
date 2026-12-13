//! A home reopened cold serves warm point reads from decoded nodes it
//! keeps within the store's budget: after one warm-up read, a read costs
//! a handful of allocations and microseconds, and the same at ten times
//! the rows; a fork and its first one-row write cost the same at ten
//! times the rows too.

use std::path::{Path, PathBuf};
use std::time::Duration;
use std::{fs, hint};

use cad_graph_court::{allocations_during, clock, config, reader, Allocated, READER, SCOPE};
use worth_authz::FieldPolicy;
use worth_home::{ForkNote, Home};
use worth_id::{EntityId, SchemaAspectId, TableId};
use worth_relational::{AspectDecl, DurabilityPolicy, Schema, MAIN};
use worth_store::FsMedia;
use worth_value::{Clock, SystemClock, Value};

const CELL: TableId = TableId::new(50);
const VALUE: SchemaAspectId = SchemaAspectId::new(50);
/// Rows per cluster: each cluster is one commit.
const PER_CLUSTER: u64 = 500;
const READS: u32 = 2_000;

fn table() -> Schema {
    Schema::builder()
        .table(CELL)
        .aspect(AspectDecl::fields(VALUE, CELL, &[FieldPolicy::Open]))
        .build()
        .expect("the cell schema is valid")
}

fn directory(name: &str) -> PathBuf {
    let directory = Path::new(env!("CARGO_TARGET_TMPDIR"))
        .join("warm-reads")
        .join(name);
    let _ = fs::remove_dir_all(&directory);
    fs::create_dir_all(&directory).unwrap();
    directory
}

fn open(directory: &Path) -> Home {
    Home::open(FsMedia::open(directory).unwrap(), table(), config(&clock()))
        .expect("the cell home opens")
        .0
}

/// A checkpointed home of `rows` cells on files, reopened cold; answers
/// it with the cell in the middle.
fn cold_home(name: &str, rows: u64) -> (Home, EntityId) {
    let directory = directory(name);
    let middle = {
        let home = open(&directory);
        home.act(MAIN, reader).unwrap();
        let mut cells = Vec::new();
        for cluster in 0..rows / PER_CLUSTER {
            let (made, _) = home
                .act(MAIN, |tx| {
                    (0..PER_CLUSTER)
                        .map(|at| {
                            let cell = tx.create(CELL, cluster + 1, SCOPE)?;
                            tx.put(cell, VALUE, vec![Value::Int(at as i64)])?;
                            Ok(cell)
                        })
                        .collect::<Result<Vec<_>, _>>()
                })
                .unwrap();
            cells.extend(made);
        }
        home.checkpoint().unwrap();
        cells[cells.len() / 2]
    };
    (open(&directory), middle)
}

/// One warm-up read, then `READS` reads of the same cell: what one read
/// allocated and how long it took, on average.
fn warm_read_cost(home: &Home, cell: EntityId) -> (Allocated, Duration) {
    let view = home.view(MAIN, READER, None).unwrap();
    assert!(view.get(cell, VALUE).unwrap().is_some(), "the warm-up read");
    let monotonic = SystemClock::new();
    let started = monotonic.monotonic();
    let ((), allocated) = allocations_during(|| {
        for _ in 0..READS {
            hint::black_box(view.get(hint::black_box(cell), VALUE).unwrap());
        }
    });
    let elapsed = monotonic.monotonic().saturating_duration_since(started) / READS;
    let per_read = Allocated {
        count: allocated.count / u64::from(READS),
        bytes: allocated.bytes / u64::from(READS),
    };
    (per_read, elapsed)
}

#[test]
fn a_warm_point_read_after_a_cold_reopen_allocates_little_and_holds_flat_at_ten_times_the_rows() {
    let (small, small_cell) = cold_home("read-1k", 1_000);
    let (large, large_cell) = cold_home("read-10k", 10_000);
    let (small_allocs, small_time) = warm_read_cost(&small, small_cell);
    let (large_allocs, large_time) = warm_read_cost(&large, large_cell);
    println!(
        "warm point read: 1k rows {} allocs {} bytes {:?}; 10k rows {} allocs {} bytes {:?}",
        small_allocs.count,
        small_allocs.bytes,
        small_time,
        large_allocs.count,
        large_allocs.bytes,
        large_time
    );
    assert!(
        large_allocs.count < 10,
        "a warm read allocated {large_allocs:?}"
    );
    assert!(
        large_allocs.count * 4 <= small_allocs.count * 5,
        "warm read allocations grew with the rows: {small_allocs:?} vs {large_allocs:?}"
    );
    // Wall time only binds an optimized build.
    if !cfg!(debug_assertions) {
        assert!(
            large_time < Duration::from_micros(5),
            "a warm read took {large_time:?}"
        );
        assert!(
            large_time.as_nanos() * 4 <= small_time.as_nanos() * 5 + 400,
            "warm read time grew with the rows: {small_time:?} vs {large_time:?}"
        );
    }
}

/// What a fork of `MAIN` and the fork's first one-row write allocate.
fn fork_and_write_cost(home: &Home, cell: EntityId) -> Allocated {
    let warm = home
        .fork(MAIN, DurabilityPolicy::PowerLossDurable, ForkNote::None)
        .unwrap();
    home.act(warm, |tx| tx.put(cell, VALUE, vec![Value::Int(-1)]))
        .unwrap();
    allocations_during(|| {
        let fork = home
            .fork(MAIN, DurabilityPolicy::PowerLossDurable, ForkNote::None)
            .unwrap();
        home.act(fork, |tx| tx.put(cell, VALUE, vec![Value::Int(-2)]))
            .unwrap();
    })
    .1
}

#[test]
fn a_fork_and_its_first_one_row_write_cost_the_same_at_ten_times_the_rows() {
    let (small, small_cell) = cold_home("fork-1k", 1_000);
    let (large, large_cell) = cold_home("fork-10k", 10_000);
    let small_cost = fork_and_write_cost(&small, small_cell);
    let large_cost = fork_and_write_cost(&large, large_cell);
    println!(
        "fork + first write: 1k rows {} allocs {} bytes; 10k rows {} allocs {} bytes",
        small_cost.count, small_cost.bytes, large_cost.count, large_cost.bytes
    );
    assert!(
        large_cost.count * 4 <= small_cost.count * 5,
        "a fork and first write grew with the rows: {small_cost:?} vs {large_cost:?}"
    );
}
