//! What a reader being started beside a running graph may stand on. Its
//! reads name the change stamps it saw, and a stamp names one output only
//! within one history: two graphs at one revision may each have changed an
//! output there, to different values. So an extension takes a stamp only
//! from the outputs hydration brought, for as long as they do not change
//! here, however an output published here came to differ and whichever of
//! the two graphs moved. Every refusal leaves the graph as it was.

use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::Arc;

use worth_signal::{Batch, Error, NodeId, SettledParts, SettledRead, SourceId, StoreFault};

use super::same_revision_changes::{produce, row_reader, source_of_fifty};
use crate::{over_cells, serial, stamp, CellGraph};

/// The part of `parts` that settles `node`.
fn part(parts: &SettledParts<u64, i64>, node: NodeId) -> SettledParts<u64, i64> {
    let mut part = parts.clone();
    part.nodes.retain(|settled| settled.node == node);
    assert_eq!(part.nodes.len(), 1);
    part
}

/// Checks that extending `graph` by `parts` is refused for `node` and
/// leaves every output, stamp, read and mark as it was.
fn refuse_extension(graph: &mut CellGraph, parts: SettledParts<u64, i64>, node: NodeId, on: &str) {
    let standing = |graph: &CellGraph| {
        let marked = graph.marked();
        (graph.revision(), marked, graph.export_settled())
    };
    let before = standing(graph);
    let refused = Err(StoreFault::Domain(Error::InvalidSettled { node }));
    assert_eq!(graph.extend_settled(parts), refused, "{on}");
    assert_eq!(standing(graph), before, "{on}");
}

fn output(graph: &mut CellGraph, node: NodeId) -> i64 {
    let output = graph.get(node, &serial()).expect("get");
    *output.expect("an output")
}

/// `reader` reads key 5, holding 50, and `down` adds 1 to it. Both are
/// lazy, so nothing has evaluated either.
struct Chain {
    graph: CellGraph,
    source: SourceId,
    reader: NodeId,
    down: NodeId,
}

fn chain() -> Chain {
    let (mut graph, source) = source_of_fifty();
    let reader = graph.add(row_reader(source).lazy()).expect("reader");
    let down = over_cells(move |reads| Ok(*reads.get(reader)? + 1));
    let down = graph.add(down.lazy()).expect("down");
    Chain {
        graph,
        source,
        reader,
        down,
    }
}

impl Chain {
    fn read(&mut self) -> i64 {
        output(&mut self.graph, self.reader)
    }

    fn take_over(&mut self) {
        produce(&mut self.graph, self.source, 7);
    }

    /// Moves the revision on, changing nothing.
    fn move_on(&mut self) {
        self.graph.commit(stamp(2), Batch::new()).expect("commit");
    }
}

#[test]
fn an_extension_refuses_a_reader_of_an_output_published_here_whichever_graph_moved_it() {
    type Moves = fn(&mut Chain);
    let untouched: Moves = |_| {};
    let taken_over: Moves = |chain| chain.take_over();
    let cases: [(&str, Moves, Moves, (i64, i64)); 6] = [
        // No reader of the key is known when the producer takes it.
        ("taken over unread", untouched, taken_over, (51, 7)),
        (
            "taken over once read",
            untouched,
            |chain| {
                assert_eq!(chain.read(), 50);
                chain.take_over();
            },
            (51, 7),
        ),
        ("taken over by the exporter", taken_over, untouched, (8, 50)),
        (
            "taken over by the exporter once read",
            |chain| {
                assert_eq!(chain.read(), 50);
                chain.take_over();
            },
            untouched,
            (8, 50),
        ),
        (
            "taken over before a commit",
            |chain| {
                assert_eq!(chain.read(), 50);
                chain.move_on();
            },
            |chain| {
                chain.take_over();
                assert_eq!(chain.read(), 7);
                chain.move_on();
            },
            (51, 7),
        ),
        ("never taken over", untouched, untouched, (51, 50)),
    ];
    for (on, exporter_moves, importer_moves, (exported, read)) in cases {
        let mut exporter = chain();
        exporter_moves(&mut exporter);
        let down = exporter.down;
        assert_eq!(output(&mut exporter.graph, down), exported, "{on}");
        let below = part(&exporter.graph.export_settled(), down);

        let mut cold = chain();
        importer_moves(&mut cold);
        assert_eq!(cold.read(), read, "{on}");
        // Both graphs changed `reader` at revision 1.
        refuse_extension(&mut cold.graph, below, down, on);
        assert_eq!(output(&mut cold.graph, down), read + 1, "{on}");
    }
}

#[test]
fn an_extension_refuses_a_reader_of_an_input_declared_or_written_here() {
    let declare = |value| {
        let mut graph = CellGraph::new();
        graph.commit(stamp(1), Batch::new()).expect("revision");
        let input = graph.add_input(value).expect("input");
        let down = over_cells(move |reads| Ok(*reads.get(input)? + 1)).lazy();
        let down = graph.add(down).expect("down");
        (graph, input, down)
    };
    let write = |graph: &mut CellGraph, input, value| {
        let mut batch = Batch::new();
        batch.set(input, value);
        graph.commit(stamp(2), batch).expect("write");
    };
    let (mut exporter, input, down) = declare(50);
    assert_eq!(output(&mut exporter, down), 51);
    let parts = exporter.export_settled();

    let (mut declared, ..) = declare(7);
    refuse_extension(&mut declared, part(&parts, down), down, "declared");
    let (mut brought, ..) = declare(7);
    let whole = part(&parts, input);
    brought.hydrate_settled_subset(whole).expect("input");
    brought
        .extend_settled(part(&parts, down))
        .expect("the exporter's input");
    assert_eq!(brought.peek(down).expect("peek"), Some(&51));

    write(&mut exporter, input, 60);
    assert_eq!(output(&mut exporter, down), 61);
    let later = part(&exporter.export_settled(), down);
    let (mut written, ..) = declare(7);
    let whole = part(&parts, input);
    written.hydrate_settled_subset(whole).expect("input");
    write(&mut written, input, 8);
    refuse_extension(&mut written, later, down, "written");
    assert_eq!(output(&mut written, down), 9);
}

#[test]
fn an_extension_stands_on_hydrated_outputs_until_they_change_here() {
    let shown = Arc::new(AtomicU64::new(50));
    let declare = || {
        let shown = Arc::clone(&shown);
        let (mut graph, source) = source_of_fifty();
        let host = over_cells(move |_| Ok(shown.load(Ordering::Relaxed) as i64));
        let host = graph.add(host).expect("host");
        let down = over_cells(move |reads| Ok(*reads.get(host)? + 1)).lazy();
        let down = graph.add(down).expect("down");
        (graph, source, host, down)
    };
    let (mut exporter, _, host, down) = declare();
    assert_eq!(output(&mut exporter, down), 51);
    let brought = part(&exporter.export_settled(), host);
    exporter.commit(stamp(2), Batch::new()).expect("commit");
    let below = part(&exporter.export_settled(), down);

    let again = |graph: &mut CellGraph, value: u64| {
        shown.store(value, Ordering::Relaxed);
        graph.reschedule(&[host]).expect("reschedule");
        graph.settle_eager(&serial()).expect("settle")
    };
    let (mut cold, source, ..) = declare();
    cold.hydrate_settled_subset(brought).expect("hydrate");
    let mut moved = cold.clone();

    // Another key taken over, a run that ends equal and a commit past both
    // each leave the hydrated output, and its stamp, as they were.
    produce(&mut cold, source, 7);
    assert_eq!(again(&mut cold, 50).cut_off(), 1);
    cold.commit(stamp(2), Batch::new()).expect("commit");
    cold.extend_settled(below.clone()).expect("extend");
    assert_eq!(cold.peek(down).expect("peek"), Some(&51));
    assert!(cold.is_current(down).expect("current"));

    // Changed at the revision it came at, it keeps only the stamp.
    assert_eq!(again(&mut moved, 7).changed(), [host]);
    moved.commit(stamp(2), Batch::new()).expect("commit");
    refuse_extension(&mut moved, below, down, "changed here");
    assert_eq!(output(&mut moved, down), 8);
}

/// A lazy reader of key 5, tolerating moves below 5, and one of its output.
fn tolerant_chain() -> (CellGraph, SourceId, NodeId, NodeId) {
    let (mut graph, source) = source_of_fifty();
    let near = row_reader(source).within(|then: &i64, now: &i64| (then - now).abs() < 5);
    let near = graph.add(near.lazy()).expect("near");
    let above = over_cells(move |reads| Ok(*reads.get(near)? + 1)).lazy();
    let above = graph.add(above).expect("above");
    (graph, source, near, above)
}

#[test]
fn an_extension_after_a_move_within_tolerance_refuses_exact_readers_and_admits_tolerant_ones() {
    let (mut exporter, _, near, above) = tolerant_chain();
    assert_eq!(output(&mut exporter, above), 51);
    let parts = exporter.export_settled();
    let exact = part(&parts, above);
    let mut about = exact.clone();
    let [SettledRead::Node { tolerant, .. }] = &mut about.nodes[0].reads[..] else {
        panic!("one node read")
    };
    *tolerant = true;
    let moved_to = |value| {
        let (mut graph, source, ..) = tolerant_chain();
        let brought = part(&parts, near);
        graph.hydrate_settled_subset(brought).expect("hydrate");
        produce(&mut graph, source, value);
        assert_eq!(output(&mut graph, near), value);
        graph
    };

    let mut close = moved_to(53);
    refuse_extension(&mut close, exact, above, "exact");
    close.extend_settled(about.clone()).expect("extend");
    assert_eq!(close.peek(above).expect("peek"), Some(&51));
    refuse_extension(&mut moved_to(60), about, above, "beyond tolerance");
}

#[test]
fn stating_the_reads_of_a_held_output_refuses_another_value_or_tolerance_anchor() {
    let (mut exporter, _, near, _) = tolerant_chain();
    assert_eq!(output(&mut exporter, near), 50);
    let whole = part(&exporter.export_settled(), near);
    assert_eq!(
        (whole.nodes[0].value, whole.nodes[0].anchor),
        (Some(50), Some(50))
    );
    assert!(matches!(
        whole.nodes[0].reads[..],
        [SettledRead::Row { .. }]
    ));

    let (mut cold, ..) = tolerant_chain();
    let mut held = whole.clone();
    held.nodes[0].reads.clear();
    cold.extend_settled(held).expect("hold");
    let mut value = whole.clone();
    value.nodes[0].value = Some(51);
    let mut anchor = whole.clone();
    anchor.nodes[0].anchor = Some(48);
    let mut unanchored = whole.clone();
    unanchored.nodes[0].anchor = None;
    let others = [
        ("value", value),
        ("anchor", anchor),
        ("no anchor", unanchored),
    ];
    for (on, other) in others {
        refuse_extension(&mut cold, other, near, on);
    }
    cold.extend_settled(whole.clone()).expect("state reads");
    assert_eq!(part(&cold.export_settled(), near), whole);
}
