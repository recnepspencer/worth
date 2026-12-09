//! Explanations come from recorded reads and their change stamps alone.

use worth_signal::{AspectMask, Batch, Cause, FreshNode, Graph, Reading};

use crate::{serial, set_inputs, stamp};

#[test]
fn why_changed_follows_the_newest_read_down_to_the_input_written() {
    let mut graph: Graph<u64, i64> = Graph::new();
    let quiet = graph.add_input(1).expect("quiet");
    let busy = graph.add_input(1).expect("busy");
    let sum = graph
        .add(FreshNode::new(move |reads| {
            Ok(reads.get(quiet)? + reads.get(busy)?)
        }))
        .expect("sum");
    let top = graph
        .add(FreshNode::new(move |reads| Ok(reads.get(sum)? * 2)))
        .expect("top");
    graph.settle_eager(&serial()).expect("settle");
    set_inputs(&mut graph, 1, &[(quiet, 2)]);
    set_inputs(&mut graph, 2, &[(busy, 5)]);
    graph.settle_eager(&serial()).expect("settle");

    let chain = graph.why_changed(top).expect("why");
    let expected = [
        Cause::Node {
            node: top,
            at: stamp(2),
        },
        Cause::Node {
            node: sum,
            at: stamp(2),
        },
        Cause::Input {
            node: busy,
            at: stamp(2),
        },
    ];
    assert_eq!(chain, expected);
}

#[test]
fn why_changed_ends_at_the_row_or_range_that_moved() {
    let mut graph: Graph<u64, i64> = Graph::new();
    let rows = graph.add_source();
    let single = graph
        .add(FreshNode::new(move |reads| {
            Ok(reads.row(rows, &3, AspectMask::ALL)?.copied().unwrap_or(0))
        }))
        .expect("single");
    let total = graph
        .add(FreshNode::new(move |reads| {
            let mut sum = 0;
            reads.scan(rows, &10..=&20, |_, value| sum += value)?;
            Ok(sum)
        }))
        .expect("total");
    let mut batch = Batch::new();
    batch
        .put(rows, 3, 1, AspectMask::ALL)
        .put(rows, 15, 4, AspectMask::ALL);
    graph.commit(stamp(1), batch).expect("commit");
    graph.settle_eager(&serial()).expect("settle");

    assert_eq!(
        graph.why_changed(single).expect("why")[1],
        Cause::Row {
            source: rows,
            key: 3,
            at: stamp(1)
        }
    );
    let range = Cause::Range {
        source: rows,
        low: 10,
        high: 20,
        at: stamp(1),
    };
    assert_eq!(graph.why_changed(total).expect("why")[1], range);
    let readings = graph.explain(total).expect("explain").readings;
    let expected = Reading::Range {
        source: rows,
        low: 10,
        high: 20,
        rows_seen: 1,
        rows_now: 1,
        newest_now: Some(stamp(1)),
    };
    assert_eq!(readings, [expected]);
}
