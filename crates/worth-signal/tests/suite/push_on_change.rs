//! Push-on-change settlement: only a change pushed past early cutoff
//! reaches a node, everything else in the dirty cone is swept unevaluated,
//! a dropped and recreated edge binds to the current change, and settling
//! that stops early or pulls on demand loses no pushed change. Neither a
//! gate holding a node back nor edges flipping direction trip it up.

use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::Arc;

use worth_exec::{CancellationSource, ExecutionBudget, ExecutionRequestPolicy, Work};
use worth_signal::{AspectMask, Batch, Condition, Error, FreshNode, Graph, NodeId, Reading};

use crate::{over_cells, serial, set_inputs, stamp, Cell, CellGraph, Table};

type Counted = (
    Graph<u64, i64>,
    NodeId,
    NodeId,
    Vec<NodeId>,
    Arc<AtomicUsize>,
);

/// `clamp = min(input, 10)`, read by 50 eager readers, a lazy reader and an
/// eager reader of that lazy node; every reader counts its runs.
fn behind_a_clamp() -> Counted {
    let mut graph: Graph<u64, i64> = Graph::new();
    let input = graph.add_input(20).expect("input");
    let clamp = graph
        .add(FreshNode::new(move |reads| {
            Ok(i64::min(*reads.get(input)?, 10))
        }))
        .expect("clamp");
    let runs = Arc::new(AtomicUsize::new(0));
    let counted = |runs: &Arc<AtomicUsize>, upstream: NodeId| {
        let runs = Arc::clone(runs);
        FreshNode::new(move |reads| {
            runs.fetch_add(1, Ordering::Relaxed);
            Ok(*reads.get(upstream)? + 1)
        })
    };
    let mut readers: Vec<NodeId> = (0..50)
        .map(|_| graph.add(counted(&runs, clamp)).expect("reader"))
        .collect();
    let lazy = graph.add(counted(&runs, clamp).lazy()).expect("lazy");
    readers.push(graph.add(counted(&runs, lazy)).expect("behind lazy"));
    graph.settle_eager(&serial()).expect("settle");
    runs.store(0, Ordering::Relaxed);
    (graph, input, lazy, readers, runs)
}

#[test]
fn unchanged_output_reaches_no_reader_and_its_whole_cone_is_swept() {
    let (mut graph, input, lazy, readers, runs) = behind_a_clamp();
    set_inputs(&mut graph, 1, &[(input, 30)]);
    assert!(graph.marked().contains(&lazy));
    let report = graph.settle_eager(&serial()).expect("settle");
    assert_eq!(
        (report.evaluated(), report.cut_off(), report.verified()),
        (1, 1, 0)
    );
    assert_eq!(
        report.swept(),
        52,
        "50 readers, the lazy node and its reader"
    );
    assert_eq!(runs.load(Ordering::Relaxed), 0);
    assert!(!graph.has_marked());

    set_inputs(&mut graph, 2, &[(input, 4)]);
    let report = graph.settle_eager(&serial()).expect("settle");
    assert_eq!((report.evaluated(), report.swept()), (53, 0));
    assert_eq!(runs.load(Ordering::Relaxed), 52);
    assert_eq!(graph.peek(readers[50]).expect("peek"), Some(&6));
    assert!(!graph.has_marked());
}

#[test]
fn dynamic_edge_recreated_after_a_missed_write_binds_to_the_current_change() {
    let mut graph: Graph<u64, i64> = Graph::new();
    let flag = graph.add_input(1).expect("flag");
    let a = graph.add_input(1).expect("a");
    let b = graph.add_input(2).expect("b");
    let chosen = graph
        .add(FreshNode::new(move |reads| match *reads.get(flag)? {
            1 => Ok(*reads.get(a)?),
            _ => Ok(*reads.get(b)?),
        }))
        .expect("chosen");
    let below = graph
        .add(FreshNode::new(move |reads| Ok(*reads.get(chosen)? * 10)))
        .expect("below");
    graph.settle_eager(&serial()).expect("settle");
    set_inputs(&mut graph, 1, &[(flag, 0)]);
    graph.settle_eager(&serial()).expect("unsubscribe from a");
    assert_eq!(graph.peek(below).expect("peek"), Some(&20));

    let mut batch = Batch::new();
    batch.set(a, 9);
    let missed = graph.commit(stamp(2), batch).expect("missed write");
    assert!(missed.entered().is_empty(), "nothing reads a any more");
    graph.settle_eager(&serial()).expect("settle");

    set_inputs(&mut graph, 3, &[(flag, 1)]);
    graph.settle_eager(&serial()).expect("resubscribe to a");
    assert_eq!(graph.peek(chosen).expect("peek"), Some(&9));
    assert_eq!(graph.peek(below).expect("peek"), Some(&90));
    let reading = graph.explain(chosen).expect("explain").readings[1].clone();
    let Reading::Node {
        node, seen, now, ..
    } = reading
    else {
        panic!("chosen reads a: {reading:?}");
    };
    assert_eq!((node, seen, now), (a, stamp(2), stamp(2)));
}

/// A chain of `links` nodes over one input, each adding one.
fn chain(links: usize) -> (Graph<u64, i64>, NodeId, Vec<NodeId>) {
    let mut graph: Graph<u64, i64> = Graph::new();
    let input = graph.add_input(0).expect("input");
    let mut nodes = Vec::new();
    let mut upstream = input;
    for _ in 0..links {
        let node = graph
            .add(FreshNode::new(move |reads| Ok(*reads.get(upstream)? + 1)))
            .expect("link");
        nodes.push(node);
        upstream = node;
    }
    graph.settle_eager(&serial()).expect("settle");
    (graph, input, nodes)
}

#[test]
fn work_running_out_keeps_every_unvisited_push_for_the_next_settlement() {
    for units in 1..12 {
        let (mut graph, input, nodes) = chain(10);
        set_inputs(&mut graph, 1, &[(input, 100)]);
        let budget = ExecutionBudget::new(Some(units), None);
        let work = Work::new(
            ExecutionRequestPolicy::Serial,
            budget,
            CancellationSource::new().token(),
        );
        match graph.settle_eager(&work) {
            Ok(_) => assert!(units >= 10, "{units} units settled ten links"),
            Err(error) => assert!(matches!(error, Error::Work(_)), "{error:?}"),
        }
        let report = graph.settle_eager(&serial()).expect("finish");
        assert_eq!(
            report.swept(),
            0,
            "{units} units: a pushed change was dropped"
        );
        assert_eq!(
            graph.peek(nodes[9]).expect("peek"),
            Some(&110),
            "{units} units"
        );
        assert!(!graph.has_marked());
    }
}

#[test]
fn change_pulled_on_demand_still_reaches_eager_readers_at_the_next_settlement() {
    let mut graph: Graph<u64, i64> = Graph::new();
    let input = graph.add_input(1).expect("input");
    let lazy = graph
        .add(FreshNode::new(move |reads| Ok(*reads.get(input)? * 2)).lazy())
        .expect("lazy");
    let mid = graph
        .add(FreshNode::new(move |reads| Ok(*reads.get(lazy)? + 1)).lazy())
        .expect("mid");
    let eager = graph
        .add(FreshNode::new(move |reads| Ok(*reads.get(mid)? * 10)))
        .expect("eager");
    graph.settle_eager(&serial()).expect("settle");
    assert_eq!(graph.peek(eager).expect("peek"), Some(&30));

    set_inputs(&mut graph, 1, &[(input, 4)]);
    assert_eq!(graph.get(lazy, &serial()).expect("get"), Some(&8));
    assert!(!graph.is_current(eager).expect("current"));
    let report = graph.settle_eager(&serial()).expect("settle");
    assert_eq!(report.swept(), 0);
    assert_eq!(graph.peek(eager).expect("peek"), Some(&90));
    assert!(!graph.has_marked());
}

#[test]
fn closed_when_gates_behind_a_cut_off_predicate_are_swept_eager_and_lazy() {
    for lazy in [false, true] {
        let mut graph: Graph<u64, i64> = Graph::new();
        let level = graph.add_input(1).expect("level");
        let value = graph.add_input(5).expect("value");
        let open = FreshNode::new(move |reads| Ok(i64::from(*reads.get(level)? > 100)));
        let open = graph.add(open).expect("open");
        let gated =
            FreshNode::new(move |reads| Ok(*reads.get(value)? * 10)).gated(Condition::When {
                node: open,
                holds: |open| *open == 1,
            });
        let gated = graph
            .add(if lazy { gated.lazy() } else { gated })
            .expect("gated");
        // A lazy gated node is settled only through an eager reader.
        let reader = graph
            .add(FreshNode::new(move |reads| Ok(*reads.get(gated)? + 1)))
            .expect("reader");
        graph.settle_eager(&serial()).expect("settle");
        assert!(graph.explain(gated).expect("explain").held, "lazy: {lazy}");

        // `open` stays 0: the gated node, held and never computed, is swept.
        set_inputs(&mut graph, 1, &[(level, 2)]);
        let report = graph.settle_eager(&serial()).expect("cut off");
        assert_eq!((report.evaluated(), report.swept()), (1, 2), "lazy: {lazy}");
        assert_eq!(graph.peek(reader).expect("peek"), None);

        set_inputs(&mut graph, 2, &[(level, 200)]);
        graph.settle_eager(&serial()).expect("open");
        assert_eq!(graph.peek(reader).expect("peek"), Some(&51), "lazy: {lazy}");
    }
}

#[test]
fn edges_flipping_direction_a_thousand_times_keep_heights_within_the_node_count() {
    // `a` produces key 1 and reads key 2 while `flag` is 1; `b` produces
    // key 2 and reads key 1 while it is 0. Each flip finds one waiting on
    // the other; debug builds check after every settle that no height
    // passed the node count.
    let mut graph = CellGraph::new();
    let source = Table::new(&mut graph).source;
    let flag = graph.add_input(1).expect("flag");
    let base = graph.add_input(3).expect("base");
    let mut flipping = |own: u64, other: u64, reads_when: i64| {
        let node = over_cells(move |reads| {
            if *reads.get(flag)? != reads_when {
                return Ok(*reads.get(base)?);
            }
            let row = reads.row(source, &other, AspectMask::ALL)?;
            Ok(row.map_or(0, |row| row.value) + 1)
        });
        graph
            .add(node.produces(source, own, |value: &i64, stamp| {
                Some(Cell {
                    value: *value,
                    stamp,
                })
            }))
            .expect("producer")
    };
    let a = flipping(1, 2, 1);
    let b = flipping(2, 1, 0);
    graph.settle_eager(&serial()).expect("settle");
    for flip in 1..=1_000_u64 {
        let on = i64::from(flip % 2 == 0);
        set_inputs(&mut graph, flip, &[(flag, on)]);
        let report = graph.settle_eager(&serial()).expect("flip");
        assert!(
            report.evaluated() <= 3,
            "flip {flip}: {}",
            report.evaluated()
        );
        let shown = (
            graph.peek(a).expect("a").copied(),
            graph.peek(b).expect("b").copied(),
        );
        let expected = if on == 1 {
            (Some(4), Some(3))
        } else {
            (Some(3), Some(4))
        };
        assert_eq!(shown, expected, "flip {flip}");
    }
}
