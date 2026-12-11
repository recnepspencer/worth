//! A scan of any size is one range dependency, validated by its range
//! summary; row reads consume only the aspects they declare.

use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::Arc;

use worth_signal::{Batch, FreshNode, NodeId};

use crate::{over_cells, serial, stamp, CellGraph, Table};

const ROWS: u64 = 65_536;

struct Scanned {
    graph: CellGraph,
    rows: Table,
    other: Table,
    parity_input: NodeId,
    total: NodeId,
    visits: Arc<AtomicU64>,
}

/// 65,536 rows, and one node summing every row behind a cut-off parity read.
fn scanned() -> Scanned {
    let mut graph = CellGraph::new();
    let mut rows = Table::new(&mut graph);
    let other = Table::new(&mut graph);
    let source = rows.source;
    let parity_input = graph.add_input(0).expect("input");
    let parity = graph
        .add(FreshNode::new(
            move |reads| Ok(reads.get(parity_input)? % 2),
        ))
        .expect("parity");
    let visits = Arc::new(AtomicU64::new(0));
    let counter = Arc::clone(&visits);
    let total = graph
        .add(over_cells(move |reads| {
            let offset = *reads.get(parity)?;
            let mut sum = offset;
            reads.scan(source, &0..=&(ROWS - 1), |_, row| {
                counter.fetch_add(1, Ordering::Relaxed);
                sum += row.value;
            })?;
            Ok(sum)
        }))
        .expect("total");
    for key in 0..ROWS {
        rows.put(key, 1);
    }
    rows.commit(&mut graph, 1).expect("commit");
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
        mut rows,
        mut other,
        total,
        visits,
        ..
    } = scanned();
    assert_eq!(graph.peek(total).expect("peek"), Some(&(ROWS as i64)));
    assert_eq!(graph.explain(total).expect("explain").readings.len(), 2);
    let scanned_once = visits.load(Ordering::Relaxed);

    let mut batch = Batch::new();
    rows.put(ROWS + 10, 7).stage(&mut batch, 2);
    other.put(5, 9).stage(&mut batch, 2);
    let invalidation = graph.commit(stamp(2), batch).expect("commit");
    assert!(invalidation.entered().is_empty());
    assert_eq!(
        graph.settle_eager(&serial()).expect("settle").evaluated(),
        0
    );
    assert_eq!(visits.load(Ordering::Relaxed), scanned_once);
}

#[test]
fn marked_scan_behind_a_cut_off_is_swept_without_rescanning_or_checking_its_range() {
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
        (1, 1, 0)
    );
    assert_eq!((report.swept(), report.range_checks()), (1, 0));
    assert_eq!(visits.load(Ordering::Relaxed), scanned_once);
    assert!(graph.is_current(total).expect("current"));
}

#[test]
fn edits_inside_the_range_re_evaluate_the_scan_once() {
    let Scanned {
        mut graph,
        mut rows,
        total,
        ..
    } = scanned();
    rows.put(123, 5).remove(7);
    rows.commit(&mut graph, 2).expect("commit");
    let report = graph.settle_eager(&serial()).expect("settle");
    assert_eq!(report.evaluated(), 1);
    assert_eq!(graph.peek(total).expect("peek"), Some(&(ROWS as i64 + 3)));

    // A row appearing inside the range reaches the scan through the range
    // index even though no node ever read that key.
    rows.put(7, 100);
    assert_eq!(
        rows.commit(&mut graph, 3).expect("commit").entered(),
        [total]
    );
}
