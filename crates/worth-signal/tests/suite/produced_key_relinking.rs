//! Readers bound to a key before a node produced it: once a producer takes
//! the key over, every such reader moves onto the producer, even one a
//! temporal gate holds back, and settled parts that still show such a read
//! are refused at hydration.

use worth_id::Stamp;
use worth_signal::{
    AsyncPolicy, Batch, Command, Completion, Error, NodeId, Reads, SettledRead, Signal, SourceId,
    Temporal, Tick, TickSpan,
};

use crate::{over_cells, serial, shown, stamp, Cell, CellGraph, Table};

fn cell(value: &i64, stamp: Stamp) -> Option<Cell> {
    Some(Cell {
        value: *value,
        stamp,
    })
}

/// A node summing the rows of `source` in `0..=9`.
fn sum_of(source: SourceId) -> worth_signal::Signal<worth_signal::SignalFamily<u64, i64, Cell>> {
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
    let after = || Temporal::After(TickSpan::new(5).expect("span"));
    let mut graph = CellGraph::new();
    let mut rows = Table::new(&mut graph);
    let source = rows.source;
    rows.put(5, 50);
    rows.commit(&mut graph, 1).expect("rows");
    let row = over_cells(move |reads| Ok(reads.row(source, &5)?.map_or(0, |row| row.value)));
    let row = graph.add(row.pace(after())).expect("row reader");
    let scan = graph.add(sum_of(source).pace(after())).expect("scan");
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
fn producer_declared_between_commits_reaches_readers_of_its_readers() {
    // Declared at the revision `reader` last changed at, the producer
    // changes `reader` without moving its change stamp: `down` and `late`
    // must not trust the stamp they saw.
    let mut graph = CellGraph::new();
    let mut rows = Table::new(&mut graph);
    let source = rows.source;
    rows.put(5, 50);
    rows.commit(&mut graph, 1).expect("rows");
    let reader = over_cells(move |reads| Ok(reads.row(source, &5)?.map_or(0, |row| row.value)));
    let reader = graph.add(reader).expect("reader");
    let down = graph
        .add(over_cells(move |reads| Ok(*reads.get(reader)? + 1)))
        .expect("down");
    let throttle = Temporal::Throttle {
        window: TickSpan::new(5).expect("span"),
        leading: true,
    };
    let late = over_cells(move |reads| Ok(*reads.get(reader)? + 1));
    let late = graph.add(late.pace(throttle)).expect("late");
    let shown = |graph: &CellGraph| {
        let peek = |node| graph.peek(node).expect("peek").copied();
        (peek(reader), peek(down), peek(late))
    };
    graph.settle_eager(&serial()).expect("settle");
    assert_eq!(shown(&graph), (Some(50), Some(51), Some(51)));

    let input = graph.add_input(7).expect("input");
    let producer = over_cells(move |reads| Ok(*reads.get(input)?));
    graph
        .add(producer.produces(source, 5, cell))
        .expect("producer");
    graph.settle_eager(&serial()).expect("declare");
    assert_eq!(shown(&graph), (Some(7), Some(8), Some(51)));
    // The throttle fired at registration; the change waits out its window.
    assert_eq!(graph.next_wake(), Some(Tick::new(5)));
    tick(&mut graph, 2, 5, &[]);
    assert_eq!(shown(&graph), (Some(7), Some(8), Some(8)));
}

#[test]
fn async_request_retaken_between_commits_reaches_its_readers() {
    // `fetch` turned ready at the revision the producer is then declared
    // at; its request moves to the producer's row, so what it serves moves
    // again without its change stamp moving.
    let mut graph = CellGraph::new();
    let mut rows = Table::new(&mut graph);
    let source = rows.source;
    rows.put(5, 50);
    rows.commit(&mut graph, 1).expect("rows");
    let fetch = Signal::request(
        AsyncPolicy::once(),
        move |reads: &mut Reads<'_, u64, i64, Cell>| {
            Ok(reads.row(source, &5)?.map_or(0, |row| row.value))
        },
    );
    let fetch = graph.add(fetch).expect("fetch");
    let reader = graph
        .add(over_cells(move |reads| Ok(shown(reads.serving(fetch)?))))
        .expect("reader");
    let started = graph.settle_eager(&serial()).expect("settle");
    assert_eq!(started.commands().len(), 1);
    let mut batch = Batch::new();
    batch.complete(
        fetch,
        crate::issued(started.commands(), fetch, 0),
        Completion::Succeeded(500),
    );
    graph.commit(stamp(2), batch).expect("complete");
    graph.settle_eager(&serial()).expect("ready");
    assert_eq!(graph.peek(reader).expect("peek"), Some(&500));

    let input = graph.add_input(7).expect("input");
    let producer = over_cells(move |reads| Ok(*reads.get(input)?));
    graph
        .add(producer.produces(source, 5, cell))
        .expect("producer");
    let retaken = graph.settle_eager(&serial()).expect("declare");
    assert!(
        matches!(retaken.commands(), [Command::Start { request: 7, .. }]),
        "{:?}",
        retaken.commands()
    );
    assert_eq!(graph.peek(reader).expect("peek"), Some(&-1));
}

#[test]
fn hydration_refuses_a_settled_scan_that_does_not_read_a_producer_inside_its_range() {
    let declare = || {
        let mut graph = CellGraph::new();
        let mut rows = Table::new(&mut graph);
        let source = rows.source;
        rows.put(3, 30);
        rows.commit(&mut graph, 1).expect("rows");
        let input = graph.add_input(7).expect("input");
        let producer = over_cells(move |reads| Ok(*reads.get(input)?));
        let producer = graph
            .add(producer.produces(source, 5, cell))
            .expect("producer");
        // The scan also reads the input, so a check that took any node read
        // for the producer's would pass it.
        let scan = over_cells(move |reads| {
            let mut sum = *reads.get(input)?;
            reads.scan(source, &0..=&9, |_, row| sum += row.value)?;
            Ok(sum)
        });
        let scan = graph.add(scan).expect("scan");
        (graph, producer, scan)
    };
    let (mut exporter, producer, scan) = declare();
    exporter.settle_eager(&serial()).expect("settle");
    assert_eq!(exporter.peek(scan).expect("peek"), Some(&44));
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
        Err(worth_signal::StoreFault::Domain(Error::InvalidSettled {
            node: scan
        }))
    );
    cold.hydrate_settled(parts).expect("hydrate");
    assert_eq!(cold.peek(scan).expect("peek"), Some(&44));
}

#[test]
fn a_ranked_producer_is_an_exact_body_read_after_both_gate_operands() {
    use worth_signal::{ReadRole, Reading};

    let mut g = CellGraph::new();
    let source = Table::new(&mut g).source;
    let enabled = g.add_input(1).unwrap();
    let at = g.add_input(2).unwrap();
    let value = g.add_input(7).unwrap();
    let producer = g
        .add(over_cells(move |r| Ok(*r.get(value)?)).produces(source, 5, cell))
        .unwrap();
    let consumer = g
        .add(
            over_cells(move |r| Ok(r.producer_value(source, &5)?.copied().unwrap_or_default()))
                .when(enabled, |v| *v > 0)
                .at(at, |v| Tick::new(u64::try_from(*v).unwrap())),
        )
        .unwrap();
    tick(&mut g, 1, 2, &[]);
    assert_eq!(g.peek(consumer), Ok(Some(&7)));
    assert!(matches!(g.explain(consumer).unwrap().readings.as_slice(), [
        Reading::Node { role: ReadRole::Predicate, .. },
        Reading::Node { role: ReadRole::Boundary, .. },
        Reading::Node { role: ReadRole::Body, node, observed: false, .. },
    ] if *node == producer));
    tick(&mut g, 2, 3, &[(value, 9)]);
    assert_eq!(g.peek(consumer), Ok(Some(&9)));
}
