//! An unchanged output stops re-evaluation below it: its readers are swept
//! without being evaluated or even verified. A cut-off node still follows
//! the reads its last evaluation made.

use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::Arc;

use worth_signal::{FreshNode, Graph};

use crate::{serial, set_inputs};

#[test]
fn branch_switch_to_an_equal_value_still_refreshes_recorded_reads() {
    let mut graph: Graph<u64, i64> = Graph::new();
    let flag = graph.add_input(1).expect("flag");
    let x = graph.add_input(7).expect("x");
    let y = graph.add_input(7).expect("y");
    let chosen = graph
        .add(FreshNode::new(move |reads| {
            if *reads.get(flag)? == 1 {
                Ok(*reads.get(x)?)
            } else {
                Ok(*reads.get(y)?)
            }
        }))
        .expect("chosen");
    let runs = Arc::new(AtomicUsize::new(0));
    let counter = Arc::clone(&runs);
    let below = graph
        .add(FreshNode::new(move |reads| {
            counter.fetch_add(1, Ordering::Relaxed);
            Ok(reads.get(chosen)? * 10)
        }))
        .expect("below");
    graph.settle_eager(&serial()).expect("settle");
    runs.store(0, Ordering::Relaxed);

    set_inputs(&mut graph, 1, &[(flag, 0)]);
    let report = graph.settle_eager(&serial()).expect("settle");
    assert_eq!(
        (report.evaluated(), report.cut_off(), report.verified()),
        (1, 1, 0)
    );
    assert_eq!(report.swept(), 1);
    assert_eq!(
        runs.load(Ordering::Relaxed),
        0,
        "the cut-off value reached no reader"
    );

    set_inputs(&mut graph, 2, &[(y, 8)]);
    let report = graph.settle_eager(&serial()).expect("settle");
    assert_eq!(report.changed(), [chosen, below]);
    assert_eq!(graph.peek(below).expect("peek"), Some(&80));

    let mut batch = worth_signal::Batch::new();
    batch.set(x, 100);
    assert!(graph
        .commit(crate::stamp(3), batch)
        .expect("commit")
        .entered()
        .is_empty());
}

#[test]
fn cut_off_node_sweeps_its_100_readers_without_evaluating_them() {
    let mut graph: Graph<u64, i64> = Graph::new();
    let input = graph.add_input(20).expect("input");
    let clamped = graph
        .add(FreshNode::new(move |reads| {
            Ok(i64::min(*reads.get(input)?, 10))
        }))
        .expect("clamp");
    let runs = Arc::new(AtomicUsize::new(0));
    let mut previous = clamped;
    for _ in 0..100 {
        let counter = Arc::clone(&runs);
        let parent = previous;
        previous = graph
            .add(FreshNode::new(move |reads| {
                counter.fetch_add(1, Ordering::Relaxed);
                Ok(reads.get(parent)? + 1)
            }))
            .expect("add");
    }
    graph.settle_eager(&serial()).expect("settle");
    runs.store(0, Ordering::Relaxed);

    set_inputs(&mut graph, 1, &[(input, 30)]);
    let report = graph.settle_eager(&serial()).expect("settle");
    assert_eq!(
        (report.evaluated(), report.cut_off(), report.verified()),
        (1, 1, 0)
    );
    assert_eq!(report.swept(), 100);
    assert_eq!(runs.load(Ordering::Relaxed), 0);
    assert!(!graph.has_marked());
    assert_eq!(graph.peek(previous).expect("peek"), Some(&110));
}
