//! Async nodes on one graph with the nodes that read them: an edit
//! invalidates and restarts them in the same settlement that brings their
//! readers up to date, and who waits on them follows what each reader read.

use worth_exec::ExecutionRequestPolicy;
use worth_signal::{
    AsyncNode, AsyncPolicy, AttemptId, Batch, Command, Completion, Error, FreshNode, Graph, NodeId,
    ObligationParts, Phase,
};

use crate::{policies, serial, set_inputs, shown, stamp, work, Fetch, Seed};

fn start(node: NodeId, attempt: u64, request: i64) -> Command<i64> {
    Command::Start {
        node,
        attempt: AttemptId::new(attempt),
        request,
    }
}

fn complete(graph: &mut Graph<u64, i64>, seq: u64, node: NodeId, attempt: u64, result: i64) {
    let mut batch = Batch::new();
    batch.complete(node, AttemptId::new(attempt), Completion::Succeeded(result));
    graph.commit(stamp(seq), batch).expect("complete");
}

#[test]
fn input_edit_restarts_the_async_node_and_its_result_settles_the_sync_reader() {
    let mut graph: Graph<u64, i64> = Graph::new();
    let price = graph.add_input(10).expect("price");
    let quote = graph
        .add(AsyncNode::new(AsyncPolicy::once(), move |reads| {
            Ok(*reads.get(price)?)
        }))
        .expect("quote");
    let total = graph
        .add(FreshNode::new(move |reads| {
            let quoted = shown(reads.serving(quote)?);
            Ok(if quoted < 0 {
                quoted
            } else {
                quoted + reads.get(price)?
            })
        }))
        .expect("total");
    let report = graph.settle_eager(&serial()).expect("settle");
    assert_eq!(report.commands(), [start(quote, 0, 10)]);
    assert_eq!(graph.peek(total), Ok(Some(&-1)));
    complete(&mut graph, 1, quote, 0, 100);
    let report = graph.settle_eager(&serial()).expect("settle");
    assert_eq!(
        (report.changed(), report.commands()),
        ([quote, total].as_slice(), [].as_slice())
    );
    assert_eq!(graph.peek(total), Ok(Some(&110)));
    // The total never pairs the new price with the old quote.
    set_inputs(&mut graph, 2, &[(price, 11)]);
    let report = graph.settle_eager(&serial()).expect("settle");
    assert_eq!(report.commands(), [start(quote, 1, 11)]);
    assert_eq!(graph.peek(total), Ok(Some(&-1)));
    complete(&mut graph, 3, quote, 1, 110);
    graph.settle_eager(&serial()).expect("settle");
    assert_eq!(graph.peek(total), Ok(Some(&121)));
}

#[test]
fn shared_async_node_stays_alive_until_its_last_reader_switches_away() {
    let mut f = Fetch::new(AsyncPolicy::once(), 2);
    assert_eq!(f.first, [f.start(0, 1)]);
    assert_eq!(f.obligation().waiters, f.readers);
    assert_eq!(f.set(f.flags[0], 0), []);
    let running = Phase::Running {
        attempt: AttemptId::new(0),
        try_number: 1,
        deadline: None,
    };
    assert_eq!(
        (f.phase(), f.obligation().waiters),
        (running, vec![f.readers[1]])
    );
    assert_eq!(f.set(f.flags[1], 0), [f.cancel(0)]);
    assert_eq!(
        (f.phase(), f.obligation().waiters),
        (Phase::Cancelled, vec![])
    );
    assert_eq!(f.set(f.flags[0], 1), [f.start(1, 1)]);
}

#[test]
fn branch_switch_cancels_the_branch_left_and_starts_the_branch_taken() {
    let mut graph: Graph<u64, i64> = Graph::new();
    let flag = graph.add_input(1).expect("flag");
    let left = graph
        .add(AsyncNode::new(AsyncPolicy::once(), |_| Ok(10)))
        .expect("left");
    let right = graph
        .add(AsyncNode::new(AsyncPolicy::once(), |_| Ok(20)))
        .expect("right");
    let either = graph
        .add(FreshNode::new(move |reads| {
            let branch = if *reads.get(flag)? == 1 { left } else { right };
            Ok(shown(reads.serving(branch)?))
        }))
        .expect("either");
    let report = graph.settle_eager(&serial()).expect("settle");
    assert_eq!(report.commands(), [start(left, 0, 10)]);
    set_inputs(&mut graph, 1, &[(flag, 0)]);
    let report = graph.settle_eager(&serial()).expect("settle");
    let cancel = Command::Cancel {
        node: left,
        attempt: AttemptId::new(0),
    };
    assert_eq!(report.commands(), [cancel, start(right, 0, 20)]);
    complete(&mut graph, 2, right, 0, 7);
    graph.settle_eager(&serial()).expect("settle");
    assert_eq!(graph.peek(either), Ok(Some(&7)));
    let mut late = Batch::new();
    late.complete(left, AttemptId::new(0), Completion::Succeeded(1));
    let refused = Error::StaleAttempt {
        current: None,
        presented: 0,
    };
    assert_eq!(graph.commit(stamp(3), late).map(|_| ()), Err(refused));
}

#[test]
fn start_cancelled_in_the_same_settlement_is_never_reported() {
    let mut f = Fetch::new(AsyncPolicy::once(), 1);
    // The new request restarts the attempt as the only reader leaves.
    let mut batch = Batch::new();
    batch.set(f.query, 2).set(f.flags[0], 0);
    assert_eq!(f.commit(batch), Ok(vec![f.cancel(0)]));
    assert_eq!(
        (f.phase(), f.obligation().next_attempt),
        (Phase::Cancelled, 2)
    );
}

type Run = (Vec<Command<i64>>, Vec<ObligationParts<i64>>, Vec<i64>);

/// Eight async nodes over eight inputs, read by 32 nodes that each switch
/// between two of them by the parity of an input; 40 commits each editing
/// an input and often completing a running attempt. Every command, the
/// records, and every reader's output.
fn switching(policy: ExecutionRequestPolicy) -> Run {
    let mut graph: Graph<u64, i64> = Graph::new();
    let inputs: Vec<NodeId> = (0..8)
        .map(|at| graph.add_input(at).expect("input"))
        .collect();
    let fetch =
        |input: NodeId| AsyncNode::new(AsyncPolicy::once(), move |reads| Ok(*reads.get(input)?));
    let fetches: Vec<NodeId> = inputs
        .iter()
        .map(|&input| graph.add(fetch(input)).expect("fetch"))
        .collect();
    let readers: Vec<NodeId> = (0..32)
        .map(|at| {
            let (switch, odd, even) =
                (inputs[at % 8], fetches[(at + 1) % 8], fetches[(at + 3) % 8]);
            let node = FreshNode::new(move |reads| {
                let branch = if *reads.get(switch)? % 2 == 1 {
                    odd
                } else {
                    even
                };
                Ok(shown(reads.serving(branch)?))
            });
            graph.add(node).expect("reader")
        })
        .collect();
    let (work, mut seed) = (work(policy), Seed(11));
    let (mut commands, mut running) = (Vec::new(), Vec::new());
    for seq in 1..=40 {
        let report = graph.settle_eager(&work).expect("settle");
        for command in report.commands() {
            match command {
                Command::Start {
                    node,
                    attempt,
                    request,
                } => running.push((*node, *attempt, *request)),
                Command::Cancel { node, attempt } => {
                    running.retain(|(n, a, _)| (n, a) != (node, attempt))
                }
            }
        }
        commands.extend_from_slice(report.commands());
        let mut batch = Batch::new();
        batch.set(inputs[seed.below(8) as usize], seed.below(100) as i64);
        if seed.below(3) > 0 && !running.is_empty() {
            let (node, attempt, request) =
                running.remove(seed.below(running.len() as u64) as usize);
            batch.complete(node, attempt, Completion::Succeeded(request * 10));
        }
        graph.commit(stamp(seq), batch).expect("commit");
    }
    graph.settle_eager(&work).expect("settle");
    let shown = readers
        .iter()
        .map(|&node| *graph.peek(node).expect("peek").expect("settled"))
        .collect();
    (commands, graph.export_obligations(), shown)
}

#[test]
fn switching_readers_over_async_nodes_settle_bit_identically_under_every_policy() {
    let [serial, rest @ ..] = policies().map(switching);
    assert!(
        serial.0.len() > 40,
        "the run starts and cancels attempts throughout"
    );
    assert!(
        serial.2.iter().any(|shown| *shown > 0),
        "some reader sees a result"
    );
    for run in rest {
        assert_eq!(run, serial);
    }
}
