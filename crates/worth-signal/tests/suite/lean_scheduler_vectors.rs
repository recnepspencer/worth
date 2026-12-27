//! Conformance with the push-on-change, produced-key and edge-recreation
//! parts of the Lean model in `proofs/lean/signal_equiv`: each vector is
//! parsed from the model file and its scenario replayed through the
//! production graph.

use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::Arc;

use worth_id::Stamp;
use worth_signal::{Error, Graph, NodeId, Pending, Reads, Signal, SourceId};

use crate::{over_cells, serial, set_inputs, Cell, CellGraph, Table};

const MODEL: &str = include_str!("../../../../proofs/lean/signal_equiv/SignalEquiv.lean");

/// The body of the Lean definition `name`, after `:=`, up to the next
/// blank line.
fn body(name: &str) -> &'static str {
    let start = MODEL
        .find(&format!("def {name} "))
        .unwrap_or_else(|| panic!("model defines {name}"));
    let text = &MODEL[start..];
    let text = &text[..text.find("\n\n").unwrap_or(text.len())];
    text.split_once(":=").expect("definition body").1
}

fn numbers(text: &str) -> Vec<u64> {
    text.split(|c: char| !c.is_ascii_digit())
        .filter(|run| !run.is_empty())
        .map(|run| run.parse().expect("number"))
        .collect()
}

#[test]
fn early_cutoff_evaluates_exactly_the_nodes_the_lean_frontier_reaches() {
    // `[(now, [evaluated...]), ...]`, one entry per `(`.
    let cases: Vec<(i64, Vec<u64>)> = body("cutoffVector")
        .split('(')
        .skip(1)
        .map(|case| {
            let values = numbers(case);
            (
                i64::try_from(values[0]).expect("input"),
                values[1..].to_vec(),
            )
        })
        .collect();
    assert_eq!(cases.len(), 2, "the model's cases were not all parsed");
    for (now, expected) in cases {
        let mut graph: Graph<u64, i64> = Graph::new();
        let input = graph.add_input(20).expect("input");
        let runs: Arc<Vec<AtomicU64>> = Arc::new((0..4).map(|_| AtomicU64::new(0)).collect());
        let counted = Arc::clone(&runs);
        let mut upstream = graph
            .add(Signal::derive(move |reads| {
                counted[0].fetch_add(1, Ordering::Relaxed);
                Ok(i64::min(*reads.get(input)?, 10))
            }))
            .expect("clamp");
        for at in 1..4 {
            let (counted, parent) = (Arc::clone(&runs), upstream);
            upstream = graph
                .add(Signal::derive(move |reads| {
                    counted[at].fetch_add(1, Ordering::Relaxed);
                    Ok(*reads.get(parent)? + 1)
                }))
                .expect("reader");
        }
        graph.settle_eager(&serial()).expect("settle");
        runs.iter().for_each(|run| run.store(0, Ordering::Relaxed));

        set_inputs(&mut graph, 1, &[(input, now)]);
        let report = graph.settle_eager(&serial()).expect("settle");
        let ran: Vec<u64> = (0..4u64)
            .filter(|at| runs[usize::try_from(*at).expect("at")].load(Ordering::Relaxed) > 0)
            .collect();
        assert_eq!(ran, expected, "input {now}");
        let reached = report.evaluated() + report.verified();
        assert_eq!(
            (reached, report.swept()),
            (expected.len() as u64, 4 - expected.len() as u64)
        );
    }
}

fn cell(value: &i64, stamp: Stamp) -> Option<Cell> {
    Some(Cell {
        value: *value,
        stamp,
    })
}

fn produced(
    reads: &mut Reads<'_, u64, i64, Cell>,
    source: SourceId,
    key: u64,
) -> Result<i64, Pending> {
    Ok(reads.row(source, &key)?.map_or(0, |row| row.value))
}

#[test]
fn pulling_the_last_produced_link_settles_the_lean_chain_vector() {
    let expected: Vec<u64> = numbers(body("producedChainVector"));
    assert_eq!(expected.len(), 8, "the model's chain was not parsed");
    let mut graph = CellGraph::new();
    let source = Table::new(&mut graph).source;
    let input = graph.add_input(1).expect("input");
    let first = over_cells(move |reads| Ok(*reads.get(input)? + 1)).produces(source, 0, cell);
    let mut links: Vec<NodeId> = vec![graph.add(first.lazy()).expect("link 0")];
    for key in 1..expected.len() as u64 {
        let link = over_cells(move |reads| Ok(produced(reads, source, key - 1)? + 1));
        links.push(
            graph
                .add(link.produces(source, key, cell).lazy())
                .expect("link"),
        );
    }
    let last = *links.last().expect("links");
    graph.get(last, &serial()).expect("pull the last link");
    let settled: Vec<u64> = links
        .iter()
        .map(|link| {
            u64::try_from(*graph.peek(*link).expect("peek").expect("settled")).expect("value")
        })
        .collect();
    assert_eq!(settled, expected);
}

#[test]
fn mutually_producing_nodes_refuse_at_the_lean_cycle_vector_node() {
    let expected = numbers(body("producedCycleVector"));
    assert_eq!(expected.len(), 1, "the model's cycle node was not parsed");
    let mut graph = CellGraph::new();
    let source = Table::new(&mut graph).source;
    let nodes: Vec<NodeId> = [(1, 2), (2, 1)]
        .into_iter()
        .map(|(own, other)| {
            let node = over_cells(move |reads| Ok(produced(reads, source, other)? + 1));
            graph
                .add(node.produces(source, own, cell))
                .expect("producer")
        })
        .collect();
    let cycle_at = nodes[usize::try_from(expected[0]).expect("index")];
    let settled = graph.settle_eager(&serial()).map(|_| ());
    assert_eq!(
        settled,
        Err(worth_signal::StoreFault::Domain(Error::Cycle {
            node: cycle_at
        }))
    );
}

#[test]
fn recreated_edge_replay_matches_the_lean_resubscribe_vector() {
    // `[(value, recomputed), ...]`: the output after each settle and
    // whether that settle evaluated the node.
    let expected: Vec<(i64, u64)> = numbers(body("resubscribeVector"))
        .chunks(2)
        .map(|pair| (i64::try_from(pair[0]).expect("value"), pair[1]))
        .collect();
    let steps: Vec<[i64; 3]> = body("resubscribeSteps")
        .split("inputsOf")
        .skip(1)
        .map(|step| {
            let values = numbers(&step[..step.find([',', ']']).expect("inputs end")]);
            [values[0], values[1], values[2]].map(|value| i64::try_from(value).expect("input"))
        })
        .collect();
    assert_eq!(steps.len(), 4, "the model's commits were not all parsed");

    let mut graph: Graph<u64, i64> = Graph::new();
    let flag = graph.add_input(1).expect("flag");
    let x = graph.add_input(7).expect("x");
    let y = graph.add_input(7).expect("y");
    let runs = Arc::new(AtomicU64::new(0));
    let counted = Arc::clone(&runs);
    let chosen = graph
        .add(Signal::derive(move |reads| {
            counted.fetch_add(1, Ordering::Relaxed);
            match *reads.get(flag)? {
                1 => Ok(*reads.get(x)?),
                _ => Ok(*reads.get(y)?),
            }
        }))
        .expect("chosen");
    let observe = |graph: &Graph<u64, i64>| {
        let value = *graph.peek(chosen).expect("peek").expect("value");
        (value, runs.swap(0, Ordering::Relaxed))
    };
    graph.settle_eager(&serial()).expect("settle");
    let mut observed = vec![observe(&graph)];
    for (seq, [f, a, b]) in steps.into_iter().enumerate() {
        set_inputs(&mut graph, seq as u64 + 1, &[(flag, f), (x, a), (y, b)]);
        // Debug builds also check every clean edge is bound to its
        // upstream's current change stamp after each settle.
        graph.settle_eager(&serial()).expect("settle");
        observed.push(observe(&graph));
    }
    assert_eq!(observed, expected);
}
