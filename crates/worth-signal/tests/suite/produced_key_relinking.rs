//! Readers bound to a key before a node produced it: once a producer takes
//! the key over, every such reader moves onto the producer, even one a
//! temporal gate holds back, and settled parts that still show such a read
//! are refused at hydration.

use worth_id::Stamp;
use worth_signal::{
    AspectMask, Batch, Condition, Error, NodeId, SettledRead, SourceId, Temporal, Tick, TickSpan,
};

use crate::{over_cells, serial, stamp, Cell, CellGraph, Table};

fn cell(value: &i64, stamp: Stamp) -> Option<Cell> {
    Some(Cell {
        value: *value,
        stamp,
    })
}

/// A node summing the rows of `source` in `0..=9`.
fn sum_of(source: SourceId) -> worth_signal::FreshNode<u64, i64, Cell> {
    over_cells(move |reads| {
        let mut sum = 0;
        reads.scan(source, &0..=&9, |_, row| sum += row.value)?;
        Ok(sum)
    })
}

fn tick(graph: &mut CellGraph, seq: u64, now: u64, writes: &[(NodeId, i64)]) {
    let mut batch = Batch::new();
    for (input, value) in writes {
        batch.set(*input, *value);
    }
    batch.advance_clock(Tick::new(now));
    graph.commit(stamp(seq), batch).expect("commit");
    graph.settle_eager(&serial()).expect("settle");
}

#[test]
fn temporally_gated_readers_move_onto_a_new_producer_once_their_gate_lets_them_run() {
    let after = || Condition::Temporal(Temporal::After(TickSpan::new(5).expect("span")));
    let mut graph = CellGraph::new();
    let mut rows = Table::new(&mut graph);
    let source = rows.source;
    rows.put(5, 50, AspectMask::ALL);
    rows.commit(&mut graph, 1).expect("rows");
    let row = over_cells(move |reads| {
        Ok(reads
            .row(source, &5, AspectMask::ALL)?
            .map_or(0, |row| row.value))
    });
    let row = graph.add(row.gated(after())).expect("row reader");
    let scan = graph.add(sum_of(source).gated(after())).expect("scan");
    let shown = |graph: &CellGraph| {
        let peek = |node| graph.peek(node).expect("peek").copied();
        (peek(row), peek(scan))
    };
    graph.settle_eager(&serial()).expect("settle");
    tick(&mut graph, 2, 5, &[]);
    assert_eq!(shown(&graph), (Some(50), Some(50)));

    // The producer takes key 5 over: both readers' reads are stale, and
    // their gates hold the change back for one span, not for ever.
    let input = graph.add_input(7).expect("input");
    let producer = over_cells(move |reads| Ok(*reads.get(input)?));
    graph
        .add(producer.produces(source, 5, cell))
        .expect("producer");
    graph.settle_eager(&serial()).expect("declare");
    assert_eq!(shown(&graph), (Some(50), Some(50)));
    assert_eq!(graph.next_wake(), Some(Tick::new(10)));
    tick(&mut graph, 3, 10, &[]);
    assert_eq!(shown(&graph), (Some(7), Some(7)));

    // They now read the producer: its next change reaches them.
    tick(&mut graph, 4, 11, &[(input, 8)]);
    assert_eq!(graph.next_wake(), Some(Tick::new(16)));
    tick(&mut graph, 5, 16, &[]);
    assert_eq!(shown(&graph), (Some(8), Some(8)));
}

#[test]
fn hydration_refuses_a_settled_scan_that_does_not_read_a_producer_inside_its_range() {
    let declare = || {
        let mut graph = CellGraph::new();
        let mut rows = Table::new(&mut graph);
        let source = rows.source;
        rows.put(3, 30, AspectMask::ALL);
        rows.commit(&mut graph, 1).expect("rows");
        let input = graph.add_input(7).expect("input");
        let producer = over_cells(move |reads| Ok(*reads.get(input)?));
        let producer = graph
            .add(producer.produces(source, 5, cell))
            .expect("producer");
        let scan = graph.add(sum_of(source)).expect("scan");
        (graph, producer, scan)
    };
    let (mut exporter, producer, scan) = declare();
    exporter.settle_eager(&serial()).expect("settle");
    assert_eq!(exporter.peek(scan).expect("peek"), Some(&37));
    let parts = exporter.export_settled();

    // Without its read of the producer, the scan's settled reads are those
    // of a scan made before key 5 was produced: its output is stale.
    let mut stale = parts.clone();
    for settled in stale
        .nodes
        .iter_mut()
        .filter(|settled| settled.node == scan)
    {
        settled
            .reads
            .retain(|read| !matches!(read, SettledRead::Node { node, .. } if *node == producer));
    }
    let (mut cold, ..) = declare();
    assert_eq!(
        cold.hydrate_settled(stale),
        Err(Error::InvalidSettled { node: scan })
    );
    cold.hydrate_settled(parts).expect("hydrate");
    assert_eq!(cold.peek(scan).expect("peek"), Some(&37));
}
