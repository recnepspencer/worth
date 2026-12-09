//! A scan of any size is one range dependency, validated by its range
//! summary; row reads consume only the aspects they declare.

use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::Arc;

use worth_id::SchemaAspectId;
use worth_signal::{AspectMask, Batch, FreshNode, Graph, NodeId, SourceId};

use crate::{serial, stamp};

const ROWS: u64 = 65_536;

struct Scanned {
    graph: Graph<u64, i64>,
    rows: SourceId,
    other: SourceId,
    parity_input: NodeId,
    total: NodeId,
    visits: Arc<AtomicU64>,
}

/// 65,536 rows, and one node summing every row behind a cut-off parity read.
fn scanned() -> Scanned {
    let mut graph: Graph<u64, i64> = Graph::new();
    let rows = graph.add_source();
    let other = graph.add_source();
    let parity_input = graph.add_input(0).expect("input");
    let parity = graph
        .add(FreshNode::new(
            move |reads| Ok(reads.get(parity_input)? % 2),
        ))
        .expect("parity");
    let visits = Arc::new(AtomicU64::new(0));
    let counter = Arc::clone(&visits);
    let total = graph
        .add(FreshNode::new(move |reads| {
            let offset = *reads.get(parity)?;
            let mut sum = offset;
            reads.scan(rows, &0..=&(ROWS - 1), |_, value| {
                counter.fetch_add(1, Ordering::Relaxed);
                sum += value;
            })?;
            Ok(sum)
        }))
        .expect("total");
    let mut batch = Batch::new();
    for key in 0..ROWS {
        batch.put(rows, key, 1, AspectMask::ALL);
    }
    graph.commit(stamp(1), batch).expect("commit");
    graph.settle_eager(&serial()).expect("settle");
    Scanned {
        graph,
        rows,
        other,
        parity_input,
        total,
        visits,
    }
}

#[test]
fn scan_of_65536_rows_is_one_dependency_and_ignores_unrelated_edits() {
    let Scanned {
        mut graph,
        rows,
        other,
        total,
        visits,
        ..
    } = scanned();
    assert_eq!(graph.peek(total).expect("peek"), Some(&(ROWS as i64)));
    assert_eq!(graph.explain(total).expect("explain").readings.len(), 2);
    let scanned_once = visits.load(Ordering::Relaxed);

    let mut batch = Batch::new();
    batch
        .put(rows, ROWS + 10, 7, AspectMask::ALL)
        .put(other, 5, 9, AspectMask::ALL);
    let invalidation = graph.commit(stamp(2), batch).expect("commit");
    assert!(invalidation.entered().is_empty());
    assert_eq!(
        graph.settle_eager(&serial()).expect("settle").evaluated(),
        0
    );
    assert_eq!(visits.load(Ordering::Relaxed), scanned_once);
}

#[test]
fn marked_scan_with_unchanged_range_is_verified_by_summary_without_rescanning() {
    let Scanned {
        mut graph,
        parity_input,
        total,
        visits,
        ..
    } = scanned();
    let scanned_once = visits.load(Ordering::Relaxed);
    let mut batch = Batch::new();
    batch.set(parity_input, 2);
    let invalidation = graph.commit(stamp(2), batch).expect("commit");
    assert!(invalidation.entered().contains(&total));

    let report = graph.settle_eager(&serial()).expect("settle");
    assert_eq!(
        (report.evaluated(), report.cut_off(), report.verified()),
        (1, 1, 1)
    );
    assert_eq!(report.range_checks(), 1);
    assert_eq!(visits.load(Ordering::Relaxed), scanned_once);
}

#[test]
fn edits_inside_the_range_re_evaluate_the_scan_once() {
    let Scanned {
        mut graph,
        rows,
        total,
        ..
    } = scanned();
    let mut batch = Batch::new();
    batch.put(rows, 123, 5, AspectMask::ALL).remove(rows, 7);
    graph.commit(stamp(2), batch).expect("commit");
    let report = graph.settle_eager(&serial()).expect("settle");
    assert_eq!(report.evaluated(), 1);
    assert_eq!(graph.peek(total).expect("peek"), Some(&(ROWS as i64 + 3)));

    // A row appearing inside the range reaches the scan through the range
    // index even though no node ever read that key.
    let mut batch = Batch::new();
    batch.put(rows, 7, 100, AspectMask::ALL);
    assert_eq!(
        graph.commit(stamp(3), batch).expect("commit").entered(),
        [total]
    );
}

#[test]
fn row_reader_wakes_only_for_written_aspects_and_presence_changes() {
    let mut graph: Graph<u64, i64> = Graph::new();
    let rows = graph.add_source();
    let name = graph.aspect(SchemaAspectId::new(1)).expect("aspect");
    let size = graph.aspect(SchemaAspectId::new(2)).expect("aspect");
    assert_eq!(graph.aspect(SchemaAspectId::new(1)).expect("aspect"), name);
    let reader = graph
        .add(FreshNode::new(move |reads| {
            Ok(reads.row(rows, &5, name)?.copied().unwrap_or(-1))
        }))
        .expect("reader");
    let mut batch = Batch::new();
    batch.put(rows, 5, 1, AspectMask::ALL);
    graph.commit(stamp(1), batch).expect("commit");
    graph.settle_eager(&serial()).expect("settle");

    let commit = |graph: &mut Graph<u64, i64>, seq, edit: &dyn Fn(&mut Batch<u64, i64>)| {
        let mut batch = Batch::new();
        edit(&mut batch);
        graph
            .commit(stamp(seq), batch)
            .expect("commit")
            .entered()
            .to_vec()
    };
    assert!(commit(&mut graph, 2, &|batch| {
        batch.put(rows, 5, 2, size);
    })
    .is_empty());
    assert_eq!(
        commit(&mut graph, 3, &|batch| {
            batch.put(rows, 5, 3, name);
        }),
        [reader]
    );
    graph.settle_eager(&serial()).expect("settle");
    assert_eq!(
        commit(&mut graph, 4, &|batch| {
            batch.put(rows, 5, 4, name.union(size));
        }),
        [reader]
    );
    graph.settle_eager(&serial()).expect("settle");
    // A write declaring no aspect is a whole-row write.
    assert_eq!(
        commit(&mut graph, 5, &|batch| {
            batch.put(rows, 5, 5, AspectMask::EMPTY);
        }),
        [reader]
    );
    graph.settle_eager(&serial()).expect("settle");
    assert_eq!(
        commit(&mut graph, 6, &|batch| {
            batch.remove(rows, 5);
        }),
        [reader]
    );
    assert_eq!(graph.get(reader, &serial()).expect("get"), Some(&-1));
}

#[test]
fn aspect_write_visits_only_that_aspects_readers_among_a_thousand() {
    let mut graph: Graph<u64, i64> = Graph::new();
    let rows = graph.add_source();
    let price = graph.aspect(SchemaAspectId::new(1)).expect("aspect");
    let label = graph.aspect(SchemaAspectId::new(2)).expect("aspect");
    let mut batch = Batch::new();
    batch.put(rows, 7, 1, AspectMask::ALL);
    graph.commit(stamp(1), batch).expect("commit");
    let mut pricers = Vec::new();
    for reader in 0..1000 {
        let aspect = if reader % 20 == 0 { price } else { label };
        let node = FreshNode::new(move |reads| Ok(*reads.row(rows, &7, aspect)?.unwrap_or(&0)));
        let node = graph.add(node).expect("reader");
        if aspect == price {
            pricers.push(node);
        }
    }
    graph.settle_eager(&serial()).expect("settle");
    let mut batch = Batch::new();
    batch.put(rows, 7, 2, price);
    let invalidation = graph.commit(stamp(2), batch).expect("commit");
    assert_eq!(invalidation.entered(), pricers);
    // One reverse-index visit per price reader; the 950 label readers cost nothing.
    assert_eq!(invalidation.cost().index(), 50);
    let report = graph.settle_eager(&serial()).expect("settle");
    assert_eq!(report.evaluated(), 50);
}
