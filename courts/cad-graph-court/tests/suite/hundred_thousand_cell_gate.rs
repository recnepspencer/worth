//! The 100k-cell gate: a synthetic graph of 100,000 cells (10,000 in debug
//! builds) and the costs a modeller pays on it — O(log N) range summaries,
//! a 2,000-row batch commit, sub-millisecond spatial queries and arena
//! updates, a diff and an undo. Run with `--release --nocapture` to read
//! the numbers.

use std::sync::atomic::AtomicUsize;
use std::sync::Arc;
use std::time::Duration;

use cad_graph_court::{
    allocations_during, body, clock, config, reader, schema, Body, BOUNDS, READING,
};
use worth_home::Home;
use worth_id::EntityId;
use worth_ptree::Aabb;
use worth_relational::MAIN;
use worth_store::{RamDisk, RamMedia};
use worth_value::{Clock, SystemClock, Value};

const RING: usize = 400;

fn target_cells() -> usize {
    if cfg!(debug_assertions) {
        10_000
    } else {
        100_000
    }
}

fn median(mut samples: Vec<Duration>) -> Duration {
    samples.sort_unstable();
    samples[samples.len() / 2]
}

/// Timed on the sanctioned monotonic clock seam.
fn timed<T>(work: impl FnOnce() -> T) -> (T, Duration) {
    let clock = SystemClock::new();
    let start = clock.monotonic();
    let result = work();
    (result, clock.monotonic().saturating_duration_since(start))
}

fn populate(home: &Home) -> Vec<Body> {
    let (mut bodies, mut cells) = (Vec::new(), 0);
    while cells < target_cells() {
        let cluster = bodies.len() as u64;
        let built = home.act(MAIN, |tx| body(tx, cluster, RING)).unwrap().0;
        cells += built.cells();
        bodies.push(built);
    }
    bodies
}

#[test]
fn a_hundred_thousand_cell_graph_meets_its_gates() {
    let clock = clock();
    let home = Home::open(
        RamMedia::new(&RamDisk::new()),
        schema(Arc::new(AtomicUsize::new(0))),
        config(&clock),
    )
    .unwrap()
    .0;
    let (bodies, build) = timed(|| populate(&home));
    let cells: usize = bodies.iter().map(Body::cells).sum();
    let reader = home.act(MAIN, reader).unwrap().0;

    // Range summary: count and newest stamp of a whole cluster, and the
    // fence re-validating that range after an unrelated commit landed.
    let mut tx = home.begin(MAIN, None).unwrap();
    let (rows, summary) = timed(|| tx.cluster_rows(0).unwrap());
    tx.put(
        bodies[0].vertices[0],
        READING,
        vec![Value::Int(-1), Value::Int(-1)],
    )
    .unwrap();
    home.act(MAIN, |tx| {
        tx.put(
            bodies[1].vertices[0],
            READING,
            vec![Value::Int(-2), Value::Int(-2)],
        )
    })
    .unwrap();
    let (fenced, revalidated) = timed(|| home.commit(tx));
    assert!(fenced.is_committed(), "{fenced:?}");

    // A 2,000-row batch commit.
    let batch: Vec<EntityId> = bodies
        .iter()
        .flat_map(|built| built.vertices.iter().copied())
        .take(2_000)
        .collect();
    let before = home.view(MAIN, reader, None).unwrap();
    let mut tx = home.begin(MAIN, None).unwrap();
    for (at, vertex) in batch.iter().enumerate() {
        tx.put(*vertex, READING, vec![Value::Int(at as i64), Value::Int(7)])
            .unwrap();
    }
    let ((receipt, batch_time), batch_allocations) =
        allocations_during(|| timed(|| home.commit(tx).into_result().unwrap()));
    assert!(receipt.changed());

    // Spatial queries on the committed head.
    let view = home.view(MAIN, reader, None).unwrap();
    let query = Aabb::new([0, 0, 0], [15, 15, 5]).unwrap();
    let spatial = median(
        (0..101)
            .map(|_| timed(|| view.spatial(BOUNDS, &query).unwrap()).1)
            .collect(),
    );
    assert_eq!(view.spatial(BOUNDS, &query).unwrap().len(), 4);

    // The visible diff of the batch.
    let (diff, diff_time) = timed(|| view.diff_from(&before).unwrap());
    assert_eq!(diff.len(), 2_000);

    // Undo and redo of the batch.
    let ((_, undo_time), undo) = allocations_during(|| timed(|| home.undo(MAIN, None).unwrap()));
    let ((_, redo_time), redo) = allocations_during(|| timed(|| home.redo(MAIN, None).unwrap()));

    // One arena reading updated, and the arena read back.
    let target = bodies[0].vertices[1];
    let arena_update = median(
        (0..21_i64)
            .map(|at| {
                timed(|| {
                    home.act(MAIN, |tx| {
                        tx.put(target, READING, vec![Value::Int(at), Value::Int(at)])
                    })
                    .unwrap()
                })
                .1
            })
            .collect(),
    );
    let view = home.view(MAIN, reader, None).unwrap();
    let (arena, arena_read) = timed(|| view.arena(READING, 0).unwrap().unwrap());
    assert_eq!(arena.entities().len(), RING);

    println!("| gate | value |");
    println!("|---|---|");
    println!("| cells / bodies | {cells} / {} |", bodies.len());
    println!("| build (one commit per body) | {build:?} |");
    println!("| cluster range summary ({rows} rows) | {summary:?} |");
    println!("| fence re-validation after a concurrent commit | {revalidated:?} |");
    println!(
        "| 2,000-row batch commit | {batch_time:?}, {} allocations, {} bytes |",
        batch_allocations.count, batch_allocations.bytes
    );
    println!("| spatial query (median of 101) | {spatial:?} |");
    println!("| diff of the batch (2,000 rows) | {diff_time:?} |");
    println!(
        "| undo of the batch | {undo_time:?}, {} allocations, {} bytes |",
        undo.count, undo.bytes
    );
    println!(
        "| redo of the batch | {redo_time:?}, {} allocations, {} bytes |",
        redo.count, redo.bytes
    );
    println!("| one arena update commit (median of 21) | {arena_update:?} |");
    println!("| arena read of one body | {arena_read:?} |");
    if !cfg!(debug_assertions) {
        assert!(
            spatial < Duration::from_millis(1),
            "spatial query {spatial:?}"
        );
        assert!(
            arena_update < Duration::from_millis(1),
            "arena update {arena_update:?}"
        );
    }
}
