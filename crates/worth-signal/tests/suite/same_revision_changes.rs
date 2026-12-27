//! A producer declared between commits changes its key's readers at the
//! revision they last changed at, so their change stamps cannot move. The
//! readers of what moved recompute anyway, and only those: an output the
//! recomputation leaves equal is still cut off, a move within tolerance
//! still spares tolerant readers, a pending debounce restarts its quiet
//! span, and no node hydration started stands for a later subset hydration
//! once anything changed. An extension refuses a reader of what changed or
//! was first evaluated since, and still admits a reader of the rest.

use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::Arc;

use worth_id::Stamp;
use worth_signal::{
    Batch, Error, NodeId, SettledParts, SettledRead, SourceId, StoreFault, Temporal, Tick, TickSpan,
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
    rows.put(5, 50);
    rows.commit(&mut graph, 1).expect("rows");
    (graph, source)
}

fn row_reader(
    source: SourceId,
) -> worth_signal::Signal<worth_signal::SignalFamily<u64, i64, Cell>> {
    over_cells(move |reads| Ok(reads.row(source, &5)?.map_or(0, |row| row.value)))
}

/// [`row_reader`], tolerating moves below 5.
fn near_reader(
    source: SourceId,
) -> worth_signal::Signal<worth_signal::SignalFamily<u64, i64, Cell>> {
    row_reader(source).within(|then: &i64, now: &i64| (then - now).abs() < 5)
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
    let gated = graph.add(gated.pace(throttle)).expect("gated");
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
        let row = reads.row(source, &5)?;
        Ok(row.map_or(0, |row| row.value) + *reads.get(bump)?)
    });
    let reader = graph.add(reader.pace(debounce)).expect("reader");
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
        Err(worth_signal::StoreFault::Domain(Error::InvalidSettled {
            node: down
        }))
    );
    assert_eq!(cold.get(down, &serial()).expect("get"), Some(&8));
}

/// The part of `parts` that settles `node`.
fn part(parts: &SettledParts<u64, i64>, node: NodeId) -> SettledParts<u64, i64> {
    let mut part = parts.clone();
    part.nodes.retain(|settled| settled.node == node);
    assert_eq!(part.nodes.len(), 1);
    part
}

/// Checks that extending `graph` by `parts` is refused for `node` and
/// leaves every output, stamp, read and mark as it was.
fn refuse_extension(graph: &mut CellGraph, parts: SettledParts<u64, i64>, node: NodeId) {
    let standing = |graph: &CellGraph| {
        let marked = graph.marked();
        (graph.revision(), marked, graph.export_settled())
    };
    let before = standing(graph);
    let invalid = Error::InvalidSettled { node };
    assert_eq!(
        graph.extend_settled(parts),
        Err(StoreFault::Domain(invalid))
    );
    assert_eq!(standing(graph), before);
}

/// `reader` reads key 5; `down` adds 1 to it and `below` 1 to that, both
/// lazy, so settling leaves them unevaluated; `other` reads key 6, which
/// nothing takes over, and lazy `beside` adds 1 to it.
struct Chain {
    graph: CellGraph,
    source: SourceId,
    reader: NodeId,
    down: NodeId,
    below: NodeId,
    beside: NodeId,
}

fn chain() -> Chain {
    let mut graph = CellGraph::new();
    let mut rows = Table::new(&mut graph);
    let source = rows.source;
    rows.put(5, 50).put(6, 60);
    rows.commit(&mut graph, 1).expect("rows");
    let reader = graph.add(row_reader(source)).expect("reader");
    let mut above = |node: NodeId| {
        let next = over_cells(move |reads| Ok(*reads.get(node)? + 1));
        graph.add(next.lazy()).expect("above")
    };
    let down = above(reader);
    let below = above(down);
    let other = over_cells(move |reads| Ok(reads.row(source, &6)?.map_or(0, |row| row.value)));
    let other = graph.add(other).expect("other");
    let beside = over_cells(move |reads| Ok(*reads.get(other)? + 1));
    let beside = graph.add(beside.lazy()).expect("beside");
    graph.settle_eager(&serial()).expect("settle");
    Chain {
        graph,
        source,
        reader,
        down,
        below,
        beside,
    }
}

#[test]
fn extension_after_a_producer_takes_a_key_over_refuses_readers_of_the_value_it_replaced() {
    let mut exporter = chain();
    let (down, below, beside) = (exporter.down, exporter.below, exporter.beside);
    for (node, value) in [(below, 52), (beside, 61)] {
        assert_eq!(
            exporter.graph.get(node, &serial()).expect("get"),
            Some(&value)
        );
    }
    let parts = exporter.graph.export_settled();

    let mut cold = chain();
    produce(&mut cold.graph, cold.source, 7);
    assert_eq!(cold.graph.peek(cold.reader).expect("peek"), Some(&7));
    // The stamps agree on `reader`, which `down` read as 50.
    refuse_extension(&mut cold.graph, part(&parts, down), down);
    // `down` is first evaluated here, over the 7, at the exporter's stamp.
    assert_eq!(cold.graph.get(down, &serial()).expect("get"), Some(&8));
    refuse_extension(&mut cold.graph, part(&parts, below), below);
    assert_eq!(cold.graph.get(below, &serial()).expect("get"), Some(&9));
    // `other` settled before the takeover, which did not reach it.
    cold.graph
        .extend_settled(part(&parts, beside))
        .expect("extend");
    assert_eq!(cold.graph.peek(beside).expect("peek"), Some(&61));
    assert!(cold.graph.is_current(beside).expect("current"));
}

#[test]
fn extension_after_a_rescheduled_reader_changed_refuses_readers_of_its_earlier_output() {
    let declare = |shown: &Arc<AtomicU64>| {
        let shown = Arc::clone(shown);
        let mut graph = CellGraph::new();
        graph.commit(stamp(1), Batch::new()).expect("revision");
        let host = over_cells(move |_| Ok(shown.load(Ordering::Relaxed) as i64));
        let host = graph.add(host).expect("host");
        let down = over_cells(move |reads| Ok(*reads.get(host)? + 1)).lazy();
        let down = graph.add(down).expect("down");
        graph.settle_eager(&serial()).expect("settle");
        (graph, host, down)
    };
    let shown = Arc::new(AtomicU64::new(50));
    let (mut exporter, _, down) = declare(&shown);
    assert_eq!(exporter.get(down, &serial()).expect("get"), Some(&51));
    let parts = exporter.export_settled();

    let (mut cold, host, _) = declare(&shown);
    shown.store(7, Ordering::Relaxed);
    cold.reschedule(&[host]).expect("reschedule");
    cold.settle_eager(&serial()).expect("settle");
    refuse_extension(&mut cold, part(&parts, down), down);
    assert_eq!(cold.get(down, &serial()).expect("get"), Some(&8));
}

#[test]
fn extension_after_a_move_within_tolerance_refuses_exact_readers_and_admits_tolerant_ones() {
    let declare = || {
        let (mut graph, source) = source_of_fifty();
        let near = graph.add(near_reader(source)).expect("near");
        let above = over_cells(move |reads| Ok(*reads.get(near)? + 1)).lazy();
        let above = graph.add(above).expect("above");
        graph.settle_eager(&serial()).expect("settle");
        (graph, source, above)
    };
    let (mut exporter, _, above) = declare();
    assert_eq!(exporter.get(above, &serial()).expect("get"), Some(&51));
    let exact = part(&exporter.export_settled(), above);
    let mut about = exact.clone();
    let [SettledRead::Node { tolerant, .. }] = &mut about.nodes[0].reads[..] else {
        panic!("one node read")
    };
    *tolerant = true;

    let (mut close, source, _) = declare();
    produce(&mut close, source, 53);
    refuse_extension(&mut close, exact, above);
    close.extend_settled(about.clone()).expect("extend");
    assert_eq!(close.peek(above).expect("peek"), Some(&51));
    let (mut far, source, _) = declare();
    produce(&mut far, source, 60);
    refuse_extension(&mut far, about, above);
}

#[test]
fn stating_the_reads_of_a_held_output_refuses_another_value_or_tolerance_anchor() {
    let declare = || {
        let (mut graph, source) = source_of_fifty();
        let near = graph.add(near_reader(source)).expect("near");
        (graph, near)
    };
    let (mut exporter, near) = declare();
    exporter.settle_eager(&serial()).expect("settle");
    let whole = part(&exporter.export_settled(), near);
    assert_eq!(
        (whole.nodes[0].value, whole.nodes[0].anchor),
        (Some(50), Some(50))
    );
    assert!(matches!(
        whole.nodes[0].reads[..],
        [SettledRead::Row { .. }]
    ));

    let (mut cold, _) = declare();
    let mut output = whole.clone();
    output.nodes[0].reads.clear();
    cold.extend_settled(output).expect("hold");
    let mut value = whole.clone();
    value.nodes[0].value = Some(51);
    let mut anchor = whole.clone();
    anchor.nodes[0].anchor = Some(48);
    let mut unanchored = whole.clone();
    unanchored.nodes[0].anchor = None;
    for other in [value, anchor, unanchored] {
        refuse_extension(&mut cold, other, near);
    }
    cold.extend_settled(whole.clone()).expect("state reads");
    assert_eq!(part(&cold.export_settled(), near), whole);
}
