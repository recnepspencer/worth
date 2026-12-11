//! Wave-by-wave settlement through `Work::map_ordered` is independent of
//! scheduling: every policy, including entry states that stop before or
//! during settlement, leaves the same graph and the same ledger.

use worth_exec::{CancellationSource, ExecutionBudget, ExecutionRequestPolicy, Work, WorkLedger};
use worth_ptree::Stamped;
use worth_signal::{Batch, Error, Explanation, FreshNode, Graph, NodeId, SettleReport};

use crate::{over_cells, policies, set_inputs, work, CellGraph, Seed, Table};

const INPUTS: usize = 16;
const LAYERS: usize = 6;
const WIDTH: usize = 48;

struct Wide {
    graph: Graph<u64, i64>,
    inputs: Vec<NodeId>,
    nodes: Vec<NodeId>,
}

/// Six layers of 48 nodes over 16 inputs. Each node reads three nodes of
/// the layer above and folds them modulo 97, so equal outputs, and with
/// them early cut-off, are common. Every fifth node also reads an earlier
/// node of its own layer when its first read is odd: a read no wave plan
/// can foresee, which settlement must pull serially.
fn wide(seed: u64) -> Wide {
    let mut seed = Seed(seed);
    let mut graph: Graph<u64, i64> = Graph::new();
    let inputs: Vec<NodeId> = (0..INPUTS)
        .map(|at| graph.add_input(at as i64).expect("input"))
        .collect();
    let mut above = inputs.clone();
    let mut nodes = Vec::new();
    for _ in 0..LAYERS {
        let mut layer: Vec<NodeId> = Vec::new();
        for column in 0..WIDTH {
            let parents: Vec<NodeId> = (0..3)
                .map(|_| above[seed.below(above.len() as u64) as usize])
                .collect();
            let sideways =
                (column % 5 == 4).then(|| layer[seed.below(layer.len() as u64) as usize]);
            let node = FreshNode::new(move |reads| {
                let mut fold = 0;
                for parent in &parents {
                    fold = (fold * 31 + reads.get(*parent)?) % 97;
                }
                if let Some(sibling) = sideways.filter(|_| fold % 2 == 1) {
                    fold = (fold + reads.get(sibling)?) % 97;
                }
                Ok(fold.min(80))
            });
            layer.push(graph.add(node).expect("add"));
        }
        nodes.extend_from_slice(&layer);
        above = layer;
    }
    Wide {
        graph,
        inputs,
        nodes,
    }
}

/// Everything observable about a graph's nodes.
fn snapshot<R>(
    graph: &Graph<u64, i64, R>,
    nodes: &[NodeId],
) -> Vec<(Option<i64>, bool, Explanation<u64>)>
where
    R: Stamped + Clone + PartialEq + Send + Sync,
{
    nodes
        .iter()
        .map(|node| {
            let value = graph.peek(*node).expect("peek").copied();
            (
                value,
                graph.is_current(*node).expect("current"),
                graph.explain(*node).expect("explain"),
            )
        })
        .collect()
}

type Step = (
    Result<SettleReport<i64>, Error>,
    WorkLedger,
    Vec<(Option<i64>, bool, Explanation<u64>)>,
);

/// Settles a seeded graph after each random commit under `policy`.
fn run(policy: ExecutionRequestPolicy, graph_seed: u64, commits: u64) -> Vec<Step> {
    let Wide {
        mut graph,
        inputs,
        nodes,
    } = wide(graph_seed);
    let mut seed = Seed(0xC0FFEE);
    let mut steps = Vec::new();
    for seq in 0..=commits {
        if seq > 0 {
            let writes: Vec<(NodeId, i64)> = (0..1 + seed.below(4))
                .map(|_| {
                    (
                        inputs[seed.below(INPUTS as u64) as usize],
                        seed.below(1000) as i64,
                    )
                })
                .collect();
            set_inputs(&mut graph, seq, &writes);
        }
        let work = work(policy);
        let report = graph.settle_eager(&work);
        steps.push((report, work.ledger(), snapshot(&graph, &nodes)));
    }
    steps
}

#[test]
fn randomized_layered_graphs_settle_identically_at_every_width() {
    for (seed, commits) in [(0x5EED, 60), (0xC0DE, 8), (0xF00D, 8)] {
        let serial = run(ExecutionRequestPolicy::Serial, seed, commits);
        let cut_off: u64 = serial
            .iter()
            .map(|(report, _, _)| report.as_ref().expect("settled").cut_off())
            .sum();
        assert!(cut_off > 0, "the workload must exercise early cut-off");
        for policy in &policies()[1..] {
            assert!(
                run(*policy, seed, commits) == serial,
                "{policy:?} diverged from serial settlement for seed {seed}"
            );
        }
    }
}

/// A wide graph with one commit pending, and what it looks like.
fn pending() -> (Wide, Vec<(Option<i64>, bool, Explanation<u64>)>) {
    let mut wide = wide(0xFACE);
    wide.graph
        .settle_eager(&work(ExecutionRequestPolicy::Serial))
        .expect("settle");
    let writes: Vec<(NodeId, i64)> = wide.inputs.iter().map(|input| (*input, 500)).collect();
    set_inputs(&mut wide.graph, 1, &writes);
    let before = snapshot(&wide.graph, &wide.nodes);
    (wide, before)
}

/// Settling under `work` must refuse with `refusal`, spend nothing and
/// change nothing.
fn refuses_untouched(wide: &mut Wide, work: &Work, refusal: worth_exec::Error) {
    let before = snapshot(&wide.graph, &wide.nodes);
    assert_eq!(wide.graph.settle_eager(work), Err(Error::Work(refusal)));
    assert_eq!(work.ledger(), WorkLedger::default());
    assert!(snapshot(&wide.graph, &wide.nodes) == before);
}

/// Over 50 commits, an already-cancelled and a zero-budget settlement each
/// leave the graph exactly as committed, and the settlement that follows
/// matches serial settlement, under every policy.
#[test]
fn already_cancelled_and_zero_budget_work_settle_nothing_for_50_commits_under_every_policy() {
    let mut runs = Vec::new();
    for policy in policies() {
        let mut wide = wide(0xFACE);
        wide.graph.settle_eager(&work(policy)).expect("settle");
        let mut seed = Seed(0xBEEF);
        let mut steps = Vec::new();
        for seq in 1..=50u64 {
            let writes: Vec<(NodeId, i64)> = (0..1 + seed.below(3))
                .map(|_| {
                    (
                        wide.inputs[seed.below(INPUTS as u64) as usize],
                        seed.below(500) as i64,
                    )
                })
                .collect();
            set_inputs(&mut wide.graph, seq, &writes);
            let source = CancellationSource::new();
            source.cancel();
            let cancelled = Work::new(policy, ExecutionBudget::UNLIMITED, source.token());
            refuses_untouched(&mut wide, &cancelled, worth_exec::Error::Cancelled);
            let empty = Work::new(
                policy,
                ExecutionBudget::new(Some(0), None),
                CancellationSource::new().token(),
            );
            refuses_untouched(
                &mut wide,
                &empty,
                worth_exec::Error::WorkCeilingReached { ceiling: 0 },
            );
            let full = work(policy);
            let report = wide.graph.settle_eager(&full).expect("settle");
            steps.push((report, full.ledger(), snapshot(&wide.graph, &wide.nodes)));
        }
        runs.push(steps);
    }
    assert!(
        runs.iter().all(|run| *run == runs[0]),
        "policies settled apart after refused entries"
    );
}

#[test]
fn budget_capped_settlement_stops_identically_and_resumes_to_the_full_result() {
    let (mut full, _) = pending();
    full.graph
        .settle_eager(&work(ExecutionRequestPolicy::Serial))
        .expect("settle");
    let settled = snapshot(&full.graph, &full.nodes);
    for ceiling in [1, 17, 60, 150] {
        let mut stopped = Vec::new();
        for policy in policies() {
            let (mut wide, _) = pending();
            let capped = Work::new(
                policy,
                ExecutionBudget::new(Some(ceiling), None),
                CancellationSource::new().token(),
            );
            let refused = wide.graph.settle_eager(&capped);
            assert_eq!(
                refused,
                Err(Error::Work(worth_exec::Error::WorkCeilingReached {
                    ceiling
                })),
                "{policy:?}"
            );
            stopped.push((capped.ledger(), snapshot(&wide.graph, &wide.nodes)));
            wide.graph.settle_eager(&work(policy)).expect("resume");
            assert!(
                snapshot(&wide.graph, &wide.nodes) == settled,
                "{policy:?} at {ceiling} resumed elsewhere"
            );
        }
        assert!(
            stopped.iter().all(|state| *state == stopped[0]),
            "policies stopped apart at {ceiling}"
        );
    }
}

/// Nodes that read through every `Reads` getter — exact and tolerant node
/// reads, row reads, range scans and the revision — settle bit-identically
/// under every policy across 30 commits.
#[test]
fn every_kind_of_read_settles_bit_identically_under_every_policy() {
    let run = |policy| {
        let mut graph = CellGraph::new();
        let mut table = Table::new(&mut graph);
        let rows = table.source;
        let input = graph.add_input(0).expect("input");
        let level = FreshNode::new(move |reads| Ok(*reads.get(input)?))
            .within(|anchor: &i64, next: &i64| (anchor - next).abs() < 50);
        let level = graph.add(level).expect("level");
        let mut nodes = vec![level];
        for column in 0..24u64 {
            let node = over_cells(move |reads| {
                let tolerant = *reads.get_within_tolerance(level)?;
                let row = reads.row(rows, &column)?.map_or(0, |row| row.value);
                let mut scanned = 0;
                reads.scan(rows, &column..=&(column + 8), |_, row| scanned += row.value)?;
                let revision = reads.revision().seq().get() as i64;
                Ok(tolerant + row * 3 + scanned + revision % 2)
            });
            nodes.push(graph.add(node).expect("node"));
        }
        let mut seed = Seed(0xD1CE);
        let mut steps = Vec::new();
        for seq in 0..=30u64 {
            if seq > 0 {
                let mut batch = Batch::new();
                batch.set(input, seed.below(200) as i64);
                for _ in 0..seed.below(4) {
                    table.put(seed.below(32), seed.below(100) as i64);
                }
                if seed.below(3) == 0 {
                    table.remove(seed.below(32));
                }
                table.stage(&mut batch, seq);
                graph.commit(crate::stamp(seq), batch).expect("commit");
            }
            let work = work(policy);
            let report = graph.settle_eager(&work);
            steps.push((report, work.ledger(), snapshot(&graph, &nodes)));
        }
        steps
    };
    let serial = run(ExecutionRequestPolicy::Serial);
    for policy in &policies()[1..] {
        assert!(
            run(*policy) == serial,
            "{policy:?} diverged from serial settlement"
        );
    }
}
