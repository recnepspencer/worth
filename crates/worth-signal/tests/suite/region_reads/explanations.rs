//! Which region an explanation names: the one a row crossed, and never
//! merely one the node read.
use std::sync::atomic::{AtomicI64, Ordering};
use std::sync::Arc;

use worth_signal::{Batch, Cause, Error, NodeId, Signal, SourceId};

use super::plane::{self, moved, span, Plane};
use crate::{serial, stamp};

/// A graph whose one reader reads two disjoint spans in order and answers
/// `answer`, below a reader that refuses to settle while it answers 13.
fn two_spans(answer: &Arc<AtomicI64>) -> (plane::SpanGraph, SourceId, NodeId) {
    let mut graph = plane::SpanGraph::new();
    let rows = worth_ptree::PTree::new(worth_ptree::HeapNodeStore::new());
    let source = graph.add_source(rows).unwrap();
    let mut wider = graph.clone();
    let answer = answer.clone();
    let reader = Signal::derive(move |reads| {
        reads.region(source, span(1, 0, 10))?;
        reads.region(source, span(1, 20, 30))?;
        Ok(answer.load(Ordering::Relaxed))
    });
    let reader = graph.add(reader).unwrap();
    wider.add_input(0).unwrap();
    wider.add_input(0).unwrap();
    let stranger = wider.add_input(0).unwrap();
    let faulty = Signal::derive(move |reads| match *reads.get(reader)? {
        13 => Ok(*reads.get(stranger)?),
        fine => Ok(fine),
    });
    graph.add(faulty).unwrap();
    graph.settle_eager(&serial()).unwrap();
    (graph, source, reader)
}

fn enters(graph: &mut plane::SpanGraph, source: SourceId, seq: u64, at: i64) {
    let mut batch = Batch::new();
    batch.crossings(source, vec![moved(None, Some((1, at)))]);
    graph.commit(stamp(seq), batch).unwrap();
}

/// The chain of an output last changed at `seq` by a row crossing `region`.
fn crossed_at(
    (source, reader): (SourceId, NodeId),
    seq: u64,
    region: plane::Span,
) -> [Cause<u64, plane::Spans>; 2] {
    let (at, region) = (stamp(seq), Arc::new(region));
    let crossed = Cause::Region { source, region, at };
    [Cause::Node { node: reader, at }, crossed]
}

#[test]
fn an_explanation_names_the_region_a_row_crossed_wherever_it_was_read() {
    let answer = Arc::new(AtomicI64::new(0));
    let (mut graph, source, reader) = two_spans(&answer);
    let first = crossed_at((source, reader), 1, span(1, 0, 10));
    answer.store(1, Ordering::Relaxed);
    enters(&mut graph, source, 1, 5);
    graph.settle_eager(&serial()).unwrap();
    assert_eq!(graph.why_changed(reader).unwrap(), first);

    // An equal answer changed nothing, so its crossing explains nothing.
    enters(&mut graph, source, 2, 25);
    graph.settle_eager(&serial()).unwrap();
    assert_eq!(graph.why_changed(reader).unwrap(), first);

    answer.store(2, Ordering::Relaxed);
    enters(&mut graph, source, 3, 26);
    graph.settle_eager(&serial()).unwrap();
    let second = crossed_at((source, reader), 3, span(1, 20, 30));
    assert_eq!(graph.why_changed(reader).unwrap(), second);
}

#[test]
fn a_refused_settlement_keeps_the_explanation_of_the_standing_output() {
    let answer = Arc::new(AtomicI64::new(0));
    let (mut graph, source, reader) = two_spans(&answer);
    answer.store(1, Ordering::Relaxed);
    enters(&mut graph, source, 1, 5);
    graph.settle_eager(&serial()).unwrap();
    let standing = crossed_at((source, reader), 1, span(1, 0, 10));

    answer.store(13, Ordering::Relaxed);
    enters(&mut graph, source, 2, 25);
    assert_eq!(graph.why_changed(reader).unwrap(), standing);
    let refused = graph.settle_eager(&serial()).unwrap_err();
    assert!(matches!(
        refused,
        worth_signal::StoreFault::Domain(Error::UnknownNode { .. })
    ));
    assert_eq!(graph.why_changed(reader).unwrap(), standing);

    // The refused crossing is still owed, and explains the retry.
    answer.store(2, Ordering::Relaxed);
    graph.settle_eager(&serial()).unwrap();
    let chain = graph.why_changed(reader).unwrap();
    assert_eq!(chain, crossed_at((source, reader), 2, span(1, 20, 30)));
}

#[test]
fn a_reopened_graph_names_no_region_until_one_is_crossed() {
    let mut plane = Plane::new();
    let reader = plane.watch(span(1, 0, 10));
    plane.settle();
    plane.write(&[(1, Some((1, 3)))]);
    plane.settle();
    let parts = plane.graph.export_settled();
    let mut plane = Plane::new();
    assert_eq!(plane.watch(span(1, 0, 10)), reader);
    plane.write(&[(1, Some((1, 3)))]);
    plane.graph.hydrate_settled(parts).unwrap();
    let node = |at| Cause::Node { node: reader, at };
    let at = plane.revision();
    assert_eq!(plane.graph.why_changed(reader).unwrap(), [node(at)]);
    plane.write(&[(2, Some((1, 4)))]);
    plane.settle();
    let (at, source) = (plane.revision(), plane.source);
    let region = Arc::new(span(1, 0, 10));
    let crossed = Cause::Region { source, region, at };
    assert_eq!(
        plane.graph.why_changed(reader).unwrap(),
        [node(at), crossed]
    );
}

#[test]
fn an_input_set_before_a_late_settlement_is_not_mistaken_for_a_crossing() {
    let mut graph = plane::SpanGraph::new();
    let rows = worth_ptree::PTree::new(worth_ptree::HeapNodeStore::new());
    let source = graph.add_source(rows).unwrap();
    let input = graph.add_input(0).unwrap();
    let reader = Signal::derive(move |reads| {
        reads.region(source, span(1, 0, 10))?;
        Ok(*reads.get(input)?)
    });
    let reader = graph.add(reader).unwrap();
    graph.settle_eager(&serial()).unwrap();
    let mut batch = Batch::new();
    batch.set(input, 1);
    graph.commit(stamp(1), batch).unwrap();
    enters(&mut graph, source, 2, 25);
    graph.settle_eager(&serial()).unwrap();
    let changed = Cause::Node {
        node: reader,
        at: stamp(2),
    };
    let set = Cause::Input {
        node: input,
        at: stamp(1),
    };
    assert_eq!(graph.why_changed(reader).unwrap(), [changed, set]);
}

/// A graph whose one reader reads a region and two inputs, and answers the
/// larger input or, when neither passes it, how often it was crossed.
struct Largest {
    graph: plane::SpanGraph,
    source: SourceId,
    inputs: [NodeId; 2],
    reader: NodeId,
    crossed: Arc<AtomicI64>,
}

impl Largest {
    /// Opens answering 2, the first input.
    fn new() -> Self {
        let mut graph = plane::SpanGraph::new();
        let rows = worth_ptree::PTree::new(worth_ptree::HeapNodeStore::new());
        let source = graph.add_source(rows).unwrap();
        let inputs = [2, 0].map(|value| graph.add_input(value).unwrap());
        let crossed = Arc::new(AtomicI64::new(0));
        let count = crossed.clone();
        let reader = Signal::derive(move |reads| {
            reads.region(source, span(1, 0, 10))?;
            let (a, b): (i64, i64) = (*reads.get(inputs[0])?, *reads.get(inputs[1])?);
            // No answer passes 4.
            Ok(a.max(b).max(count.load(Ordering::Relaxed)).min(4))
        });
        let reader = graph.add(reader).unwrap();
        graph.settle_eager(&serial()).unwrap();
        Self {
            graph,
            source,
            inputs,
            reader,
            crossed,
        }
    }

    fn set(&mut self, seq: u64, input: usize, value: i64) {
        let mut batch = Batch::new();
        batch.set(self.inputs[input], value);
        self.graph.commit(stamp(seq), batch).unwrap();
    }

    /// Crosses the region at 1 and answers 4 for the first input, set at 2.
    fn crossed_then_set() -> Self {
        let mut largest = Self::new();
        largest.crossed.store(1, Ordering::Relaxed);
        enters(&mut largest.graph, largest.source, 1, 5);
        largest.set(2, 0, 4);
        largest.graph.settle_eager(&serial()).unwrap();
        largest
    }

    fn why(&self) -> Vec<Cause<u64, plane::Spans>> {
        self.graph.why_changed(self.reader).unwrap()
    }
}

fn changed(node: NodeId, seq: u64) -> Cause<u64, plane::Spans> {
    Cause::Node {
        node,
        at: stamp(seq),
    }
}

#[test]
fn a_later_write_that_changes_nothing_leaves_the_standing_explanation() {
    let mut largest = Largest::crossed_then_set();
    let node = largest.inputs[0];
    let set = Cause::Input { node, at: stamp(2) };
    let standing = [changed(largest.reader, 2), set];
    assert_eq!(largest.why(), standing);
    largest.set(3, 1, 1);
    largest.graph.settle_eager(&serial()).unwrap();
    assert_eq!(largest.why(), standing);
}

#[test]
fn an_earlier_crossing_is_not_blamed_once_the_cause_was_written_again() {
    let mut largest = Largest::crossed_then_set();
    largest.set(3, 0, 5);
    largest.graph.settle_eager(&serial()).unwrap();
    assert_eq!(largest.why(), [changed(largest.reader, 2)]);
}

#[test]
fn without_a_crossing_a_cause_written_again_is_still_named() {
    let mut largest = Largest::new();
    largest.set(1, 0, 4);
    largest.graph.settle_eager(&serial()).unwrap();
    largest.set(2, 0, 5);
    largest.graph.settle_eager(&serial()).unwrap();
    let node = largest.inputs[0];
    let set = Cause::Input { node, at: stamp(2) };
    assert_eq!(largest.why(), [changed(largest.reader, 1), set]);
}
