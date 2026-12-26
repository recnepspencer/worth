//! Settled parts across graphs whose ids differ: a reopened graph declares
//! its nodes afresh, so after removals, reused slots or another declaration
//! order the exporter's ids name other nodes or none. Bound by the caller,
//! the parts start every node clean; unbound, they are refused rather than
//! taken for whatever the ids now name. And export leaves out everything
//! downstream of a node it cannot export in one walk.

use std::collections::BTreeMap;

use worth_signal::{Batch, Error, Graph, NodeId, Signal};

use super::settled_reopen::{exporting, Ledger};
use crate::{serial, stamp};

/// The exporting ledger after its graph removed two nodes declared before
/// it and declared `late` into a vacated slot.
fn churned() -> (Graph<u64, i64>, Ledger, NodeId) {
    let mut graph = Graph::new();
    let scratch = graph.add_input(0).expect("scratch");
    let reader = graph
        .add(Signal::derive(move |reads| Ok(reads.get(scratch)? + 1)))
        .expect("reader");
    let ledger = Ledger::declare(&mut graph);
    graph.settle_eager(&serial()).expect("settle");
    let mut batch = Batch::new();
    batch.remove(reader).remove(scratch);
    graph.commit(stamp(1), batch).expect("remove");
    let late = late(&mut graph, &ledger);
    assert_eq!(late.to_string(), "node 0 (reuse 1)");
    ledger.step(&mut graph, 2, &[(ledger.level, 8)]);
    (graph, ledger, late)
}

/// `late` triples `level`.
fn late(graph: &mut Graph<u64, i64>, ledger: &Ledger) -> NodeId {
    let level = ledger.level;
    graph
        .add(Signal::derive(move |reads| Ok(reads.get(level)? * 3)))
        .expect("late")
}

#[test]
fn bound_parts_reopen_a_churned_graph_declared_in_another_order() {
    let (mut live, ledger, late_live) = churned();
    ledger.runs();
    let parts = live.export_settled();
    assert_eq!(parts.nodes.len(), 9);
    // Declared afresh with no removal replayed: a pad first, `late` last.
    let mut cold = Graph::new();
    let pad = cold.add_input(0).expect("pad");
    let reopened = Ledger::declare(&mut cold);
    let late_cold = late(&mut cold, &reopened);
    assert!(cold.hydrate_settled(parts.clone()).is_err());
    let mut binding: BTreeMap<NodeId, NodeId> =
        ledger.nodes().into_iter().zip(reopened.nodes()).collect();
    binding.insert(late_live, late_cold);

    let mut doubled = binding.clone();
    doubled.insert(late_live, reopened.level);
    let refused = Err(worth_signal::StoreFault::Domain(Error::InvalidSettled {
        node: reopened.level,
    }));
    assert_eq!(cold.hydrate_settled_as(parts.clone(), &doubled), refused);
    let mut partial = binding.clone();
    partial.remove(&late_live);
    let refused = Err(worth_signal::StoreFault::Domain(Error::InvalidSettled {
        node: late_live,
    }));
    assert_eq!(cold.hydrate_settled_as(parts.clone(), &partial), refused);
    let mut swapped = binding.clone();
    swapped.insert(ledger.history, reopened.signed);
    swapped.insert(ledger.signed, reopened.history);
    let refused = Err(worth_signal::StoreFault::Domain(Error::InvalidSettled {
        node: reopened.history,
    }));
    assert_eq!(cold.hydrate_settled_as(parts.clone(), &swapped), refused);

    cold.hydrate_settled_as(parts, &binding).expect("hydrate");
    let report = cold.settle_eager(&serial()).expect("settle");
    assert_eq!((report.evaluated(), reopened.runs()), (0, 0));
    assert_eq!(reopened.values(&cold), ledger.values(&live));
    assert_eq!(cold.peek(late_cold), Ok(Some(&24)));
    assert_eq!(cold.peek(pad), Ok(Some(&0)));
    for (at, writes) in ledger.steps().into_iter().enumerate() {
        let seq = at as u64 + 3;
        let bound: Vec<(NodeId, i64)> = writes
            .iter()
            .map(|(node, value)| (binding[node], *value))
            .collect();
        let live_runs = ledger.step(&mut live, seq, &writes);
        assert_eq!(reopened.step(&mut cold, seq, &bound), live_runs, "{seq}");
        assert_eq!(reopened.values(&cold), ledger.values(&live), "commit {seq}");
        assert_eq!(cold.peek(late_cold).ok(), live.peek(late_live).ok());
    }
}

#[test]
fn ids_of_the_same_declarations_bind_to_themselves() {
    let (live, ledger) = exporting();
    let mut cold = Graph::new();
    let reopened = Ledger::declare(&mut cold);
    let binding = ledger.nodes().into_iter().zip(reopened.nodes()).collect();
    cold.hydrate_settled_as(live.export_settled(), &binding)
        .expect("hydrate");
    assert_eq!(reopened.values(&cold), ledger.values(&live));
}

#[test]
fn export_leaves_out_a_deep_chain_under_a_held_head_in_one_walk() {
    const DEPTH: usize = 5_000;
    let mut graph: Graph<u64, i64> = Graph::new();
    let gate = graph.add_input(1).expect("gate");
    let base = graph.add_input(1).expect("base");
    let head = Signal::derive(move |reads| Ok(*reads.get(base)?));
    let mut last = graph.add(head.when(gate, |gate| *gate != 0)).expect("head");
    for _ in 0..DEPTH {
        let upstream = last;
        last = graph
            .add(Signal::derive(move |reads| Ok(reads.get(upstream)? + 1)))
            .expect("link");
    }
    graph.settle_eager(&serial()).expect("settle");
    assert_eq!(graph.export_settled().nodes.len(), DEPTH + 3);
    let mut batch = Batch::new();
    batch.set(gate, 0);
    graph.commit(stamp(1), batch).expect("close");
    graph.settle_eager(&serial()).expect("settle");
    assert_eq!(graph.peek(last), Ok(Some(&(DEPTH as i64 + 1))));
    let exported: Vec<NodeId> = graph
        .export_settled()
        .nodes
        .iter()
        .map(|node| node.node)
        .collect();
    assert_eq!(exported, vec![gate, base]);
}
