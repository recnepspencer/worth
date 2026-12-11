//! A producer declared between commits changes its key's readers at the
//! revision they last changed at, so their change stamps cannot move. The
//! readers of what moved recompute anyway, and only those: an output the
//! recomputation leaves equal is still cut off, a move within tolerance
//! still spares tolerant readers, a pending debounce restarts its quiet
//! span, and no node hydration started stands for a later subset hydration
//! once anything changed.

use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::Arc;

use worth_id::Stamp;
use worth_signal::{
    AspectMask, Batch, Condition, Error, NodeId, SourceId, Temporal, Tick, TickSpan,
};

use crate::{over_cells, serial, stamp, Cell, CellGraph, Table};

fn cell(value: &i64, stamp: Stamp) -> Option<Cell> {
    Some(Cell {
        value: *value,
        stamp,
    })
}

/// A graph whose source holds `50` at key 5, settled at stamp 1.
fn source_of_fifty() -> (CellGraph, SourceId) {
    let mut graph = CellGraph::new();
    let mut rows = Table::new(&mut graph);
    let source = rows.source;
    rows.put(5, 50, AspectMask::ALL);
    rows.commit(&mut graph, 1).expect("rows");
    (graph, source)
}

fn row_reader(source: SourceId) -> worth_signal::FreshNode<u64, i64, Cell> {
    over_cells(move |reads| {
        Ok(reads
            .row(source, &5, AspectMask::ALL)?
            .map_or(0, |row| row.value))
    })
}

/// Declares a producer of key 5 with `value` and settles, between commits.
fn produce(graph: &mut CellGraph, source: SourceId, value: i64) -> worth_signal::SettleReport<i64> {
    let input = graph.add_input(value).expect("input");
    let producer = over_cells(move |reads| Ok(*reads.get(input)?));
    graph
        .add(producer.produces(source, 5, cell))
        .expect("producer");
    graph.settle_eager(&serial()).expect("declare")
}

fn counted(runs: &Arc<AtomicU64>) -> impl Fn() + Send + Sync + 'static {
    let runs = Arc::clone(runs);
    move || {
        runs.fetch_add(1, Ordering::Relaxed);
    }
}

#[test]
fn recomputed_reader_left_equal_is_cut_off_and_wakes_nothing_below() {
    let (mut graph, source) = source_of_fifty();
    let reader = graph.add(row_reader(source)).expect("reader");
    let parity = graph
        .add(over_cells(move |reads| Ok(*reads.get(reader)? % 2)))
        .expect("parity");
    let runs = Arc::new(AtomicU64::new(0));
    let tick = counted(&runs);
    let below = over_cells(move |reads| {
        tick();
        Ok(*reads.get(parity)? + 1)
    });
    let below = graph.add(below).expect("below");
    let throttle = Temporal::Throttle {
        window: TickSpan::new(5).expect("span"),
        leading: true,
    };
    let gated = over_cells(move |reads| Ok(*reads.get(parity)? + 2));
    let gated = graph
        .add(gated.gated(Condition::Temporal(throttle)))
        .expect("gated");
    graph.settle_eager(&serial()).expect("settle");
    runs.store(0, Ordering::Relaxed);

    // 50 becomes 52: `reader` moves, `parity` recomputes to the same 0.
    let report = produce(&mut graph, source, 52);
    assert_eq!(graph.peek(reader).expect("peek"), Some(&52));
    assert!(report.changed().contains(&reader));
    assert!(
        !report.changed().contains(&parity),
        "{:?}",
        report.changed()
    );
    assert_eq!(report.cut_off(), 1);
    assert_eq!(runs.load(Ordering::Relaxed), 0, "below re-evaluated");
    assert_eq!(
        (
            graph.peek(below).expect("peek"),
            graph.peek(gated).expect("peek")
        ),
        (Some(&1), Some(&2))
    );
    assert_eq!(graph.next_wake(), None, "a gate below was woken");
}

#[test]
fn producer_of_the_value_already_read_leaves_its_readers_cut_off() {
    let (mut graph, source) = source_of_fifty();
    let reader = graph.add(row_reader(source)).expect("reader");
    let runs = Arc::new(AtomicU64::new(0));
    let tick = counted(&runs);
    let below = over_cells(move |reads| {
        tick();
        Ok(*reads.get(reader)? + 1)
    });
    let below = graph.add(below).expect("below");
    graph.settle_eager(&serial()).expect("settle");
    runs.store(0, Ordering::Relaxed);

    // `reader` now reads the producer, which makes the 50 it read before.
    let report = produce(&mut graph, source, 50);
    assert!(
        !report.changed().contains(&reader),
        "{:?}",
        report.changed()
    );
    assert_eq!(runs.load(Ordering::Relaxed), 0, "below re-evaluated");
    assert_eq!(graph.peek(below).expect("peek"), Some(&51));
}

/// Commits `writes` at revision `seq` with the clock at `now`, and settles.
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
fn pending_debounce_restarts_its_quiet_span_when_a_producer_takes_its_key_over() {
    let (mut graph, source) = source_of_fifty();
    let bump = graph.add_input(0).expect("bump");
    let debounce = Temporal::Debounce(TickSpan::new(5).expect("span"));
    let reader = over_cells(move |reads| {
        let row = reads.row(source, &5, AspectMask::ALL)?;
        Ok(row.map_or(0, |row| row.value) + *reads.get(bump)?)
    });
    let reader = graph
        .add(reader.gated(Condition::Temporal(debounce)))
        .expect("reader");
    graph.settle_eager(&serial()).expect("settle");
    tick(&mut graph, 2, 5, &[]);
    let shown = |graph: &CellGraph| graph.peek(reader).expect("peek").copied();
    assert_eq!(shown(&graph), Some(50));

    // A change at tick 6 is pending until 11; at tick 9 a producer takes
    // key 5 over, a second change, so quiet must last until 14.
    tick(&mut graph, 3, 6, &[(bump, 1)]);
    assert_eq!(graph.next_wake(), Some(Tick::new(11)));
    tick(&mut graph, 4, 9, &[]);
    produce(&mut graph, source, 52);
    assert_eq!(graph.next_wake(), Some(Tick::new(14)));
    tick(&mut graph, 5, 11, &[]);
    assert_eq!(shown(&graph), Some(50), "fired before the quiet span");
    tick(&mut graph, 6, 14, &[]);
    assert_eq!(shown(&graph), Some(53));
}

#[test]
fn move_within_tolerance_spares_tolerant_readers_and_one_beyond_reaches_them() {
    for (value, tolerant_sees) in [(52, 50), (60, 60)] {
        let (mut graph, source) = source_of_fifty();
        let near = |anchor: &i64, next: &i64| (anchor - next).abs() < 5;
        let reader = graph.add(row_reader(source).within(near)).expect("reader");
        let exact = graph
            .add(over_cells(move |reads| Ok(*reads.get(reader)?)))
            .expect("exact");
        let runs = Arc::new(AtomicU64::new(0));
        let tick = counted(&runs);
        let tolerant = over_cells(move |reads| {
            tick();
            Ok(*reads.get_within_tolerance(reader)?)
        });
        let tolerant = graph.add(tolerant).expect("tolerant");
        graph.settle_eager(&serial()).expect("settle");
        runs.store(0, Ordering::Relaxed);

        produce(&mut graph, source, value);
        assert_eq!(graph.peek(exact).expect("peek"), Some(&value));
        assert_eq!(graph.peek(tolerant).expect("peek"), Some(&tolerant_sees));
        let tolerant_runs = u64::from(tolerant_sees == value);
        assert_eq!(runs.load(Ordering::Relaxed), tolerant_runs, "to {value}");
    }
}

#[test]
fn subset_hydration_after_a_producer_is_declared_refuses_a_stale_reader_of_hydrated_nodes() {
    // `down` reads `reader` and is lazy, so settling leaves it unevaluated.
    let declare = |graph: &mut CellGraph, source: SourceId| -> (NodeId, NodeId) {
        let reader = graph.add(row_reader(source)).expect("reader");
        let down = over_cells(move |reads| Ok(*reads.get(reader)? + 1)).lazy();
        (reader, graph.add(down).expect("down"))
    };
    let (mut exporter, source) = source_of_fifty();
    let (reader, down) = declare(&mut exporter, source);
    exporter.settle_eager(&serial()).expect("settle");
    assert_eq!(exporter.get(down, &serial()).expect("get"), Some(&51));
    let parts = exporter.export_settled();
    let only = |node: NodeId| {
        let mut part = parts.clone();
        part.nodes.retain(|settled| settled.node == node);
        part
    };

    let (mut cold, source) = source_of_fifty();
    assert_eq!(declare(&mut cold, source), (reader, down));
    cold.hydrate_settled_subset(only(reader))
        .expect("hydrate reader");
    produce(&mut cold, source, 7);
    assert_eq!(cold.peek(reader).expect("peek"), Some(&7));
    // `reader` changed without its stamp moving: `down`'s exported read of
    // it no longer shows the graph, though the stamps still agree.
    assert_eq!(
        cold.hydrate_settled_subset(only(down)),
        Err(Error::InvalidSettled { node: down })
    );
    assert_eq!(cold.get(down, &serial()).expect("get"), Some(&8));
}
