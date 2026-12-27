//! Invalidation walks exactly the dirty cone, and settlement never lets a
//! node see a mix of old and new inputs.

use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::{Arc, OnceLock};

use worth_signal::{Error, Graph, NodeId, Signal};

use crate::{serial, set_inputs};

fn chain(graph: &mut Graph<u64, i64>, from: NodeId, length: usize) -> Vec<NodeId> {
    let mut links = Vec::with_capacity(length);
    let mut previous = from;
    for _ in 0..length {
        let link = Signal::derive(move |reads| Ok(reads.get(previous)? + 1));
        previous = graph.add(link).expect("add");
        links.push(previous);
    }
    links
}

#[test]
fn deep_chain_of_1200_links_walks_and_settles_each_link_once() {
    let mut graph: Graph<u64, i64> = Graph::new();
    let input = graph.add_input(0).expect("input");
    let links = chain(&mut graph, input, 1200);
    graph.settle_eager(&serial()).expect("settle");

    set_inputs(&mut graph, 1, &[(input, 10)]);
    let report = graph.settle_eager(&serial()).expect("settle");
    assert_eq!(report.evaluated(), 1200);
    assert_eq!(report.changed(), links.as_slice());
    assert_eq!(graph.peek(links[1199]).expect("peek"), Some(&1210));
}

#[test]
fn invalidation_cost_counts_index_nodes_edges_and_callbacks_apart() {
    let mut graph: Graph<u64, i64> = Graph::new();
    let input = graph.add_input(1).expect("input");
    let left = graph
        .add(Signal::derive(move |reads| Ok(reads.get(input)? * 2)))
        .expect("left");
    let right = graph
        .add(Signal::derive(move |reads| Ok(reads.get(input)? * 3)))
        .expect("right");
    let below = graph
        .add(Signal::derive(move |reads| Ok(reads.get(left)? + 1)))
        .expect("below");
    graph.subscribe(left).expect("subscribe");
    graph.subscribe(below).expect("subscribe");
    graph.settle_eager(&serial()).expect("settle");

    let mut batch = worth_signal::Batch::new();
    batch.set(input, 2);
    let invalidation = graph.commit(crate::stamp(1), batch).expect("commit");
    assert_eq!(invalidation.entered(), [left, right, below]);
    assert_eq!(invalidation.woken(), [left, below]);
    let cost = invalidation.cost();
    assert_eq!(
        (cost.index(), cost.nodes(), cost.edges(), cost.callbacks()),
        (2, 3, 1, 2)
    );
}

#[test]
fn rewriting_an_input_with_its_own_value_marks_nothing() {
    let mut graph: Graph<u64, i64> = Graph::new();
    let input = graph.add_input(5).expect("input");
    let links = chain(&mut graph, input, 10);
    graph.settle_eager(&serial()).expect("settle");

    let mut batch = worth_signal::Batch::new();
    batch.set(input, 5);
    let invalidation = graph.commit(crate::stamp(1), batch).expect("commit");
    assert!(invalidation.entered().is_empty());
    assert!(graph.is_current(links[9]).expect("current"));
}

/// Four nodes per layer, each reading all four of the layer above: any
/// node that saw two parents from different commits would count a tear.
#[test]
fn diamond_lattice_of_1000_nodes_never_shows_a_torn_read() {
    let tears = Arc::new(AtomicUsize::new(0));
    let mut graph: Graph<u64, i64> = Graph::new();
    let input = graph.add_input(0).expect("input");
    let mut layer = vec![input; 4];
    for _ in 0..250 {
        let parents = layer.clone();
        layer = (0..4)
            .map(|_| {
                let (parents, tears) = (parents.clone(), Arc::clone(&tears));
                let node = Signal::derive(move |reads| {
                    let mut seen = Vec::with_capacity(4);
                    for parent in &parents {
                        seen.push(*reads.get(*parent)?);
                    }
                    if seen.iter().any(|value| *value != seen[0]) {
                        tears.fetch_add(1, Ordering::Relaxed);
                    }
                    Ok(seen[0] + 1)
                });
                graph.add(node).expect("add")
            })
            .collect();
    }
    graph.settle_eager(&serial()).expect("settle");
    for seq in 1..=5 {
        set_inputs(&mut graph, seq, &[(input, seq as i64 * 1000)]);
        let report = graph
            .settle_eager(&crate::work(crate::policies()[2]))
            .expect("settle");
        assert_eq!(report.evaluated(), 1000);
    }
    assert_eq!(tears.load(Ordering::Relaxed), 0);
    assert_eq!(graph.peek(layer[3]).expect("peek"), Some(&5250));
}

#[test]
fn lazy_chain_settles_only_when_read_and_only_what_the_read_needs() {
    let mut graph: Graph<u64, i64> = Graph::new();
    let input = graph.add_input(0).expect("input");
    let mut previous = input;
    let mut links = Vec::new();
    for _ in 0..1500 {
        let link = Signal::derive(move |reads| Ok(reads.get(previous)? + 1)).lazy();
        previous = graph.add(link).expect("add");
        links.push(previous);
    }
    assert_eq!(
        graph.settle_eager(&serial()).expect("settle").evaluated(),
        0
    );
    assert_eq!(graph.get(links[699], &serial()).expect("get"), Some(&700));
    assert!(graph.is_current(links[699]).expect("current"));
    assert!(!graph.is_current(links[700]).expect("current"));

    set_inputs(&mut graph, 1, &[(input, 1)]);
    assert_eq!(graph.get(links[1499], &serial()).expect("get"), Some(&1501));
}

#[test]
fn reading_a_node_that_reads_back_is_refused_as_a_cycle() {
    let mut graph: Graph<u64, i64> = Graph::new();
    let flag = graph.add_input(0).expect("flag");
    let later: Arc<OnceLock<NodeId>> = Arc::new(OnceLock::new());
    let cell = Arc::clone(&later);
    let first = graph
        .add(Signal::derive(move |reads| {
            match (*reads.get(flag)?, cell.get()) {
                (1, Some(second)) => Ok(*reads.get(*second)?),
                (value, _) => Ok(value),
            }
        }))
        .expect("first");
    let second = graph
        .add(Signal::derive(move |reads| Ok(reads.get(first)? + 1)))
        .expect("second");
    later.set(second).expect("once");
    graph.settle_eager(&serial()).expect("settle");

    set_inputs(&mut graph, 1, &[(flag, 1)]);
    let refused = graph.settle_eager(&serial()).expect_err("cycle");
    assert!(
        matches!(
            refused,
            worth_signal::StoreFault::Domain(Error::Cycle { node }) if node == first || node == second
        ),
        "{refused}"
    );
}

/// `chosen` recorded only the flag; in the commit that flips the flag it
/// newly reads `doubled`, which the same commit made dirty. The read must
/// wait for `doubled` to settle instead of seeing its old value.
#[test]
fn newly_read_dirty_node_settles_before_the_switching_reader_sees_it() {
    for policy in crate::policies() {
        let mut graph: Graph<u64, i64> = Graph::new();
        let flag = graph.add_input(0).expect("flag");
        let input = graph.add_input(1).expect("input");
        let doubled = graph
            .add(Signal::derive(move |reads| Ok(reads.get(input)? * 2)))
            .expect("doubled");
        let chosen = graph
            .add(Signal::derive(move |reads| {
                if *reads.get(flag)? == 1 {
                    Ok(*reads.get(doubled)?)
                } else {
                    Ok(-1)
                }
            }))
            .expect("chosen");
        graph.settle_eager(&crate::work(policy)).expect("settle");

        set_inputs(&mut graph, 1, &[(flag, 1), (input, 50)]);
        graph.settle_eager(&crate::work(policy)).expect("settle");
        assert_eq!(graph.peek(chosen).expect("peek"), Some(&100), "{policy:?}");
    }
}
