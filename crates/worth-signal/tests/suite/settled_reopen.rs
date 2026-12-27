//! Cold reopen of what a graph remembers beyond its reads: the anchor a
//! tolerance band is measured from, an output cut off early, a history
//! node's previous output, and an open `When` gate. Parts that would start
//! a node clean when its graph could not have settled it are refused with
//! nothing changed.

use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::Arc;

use worth_signal::{
    Error, EvaluationMode, Graph, NodeId, SettledParts, SettledRead, SettledShape, Signal,
};

use crate::{serial, set_inputs};

/// Inputs `level` and `gate`; `smooth` follows `level` within 5 and
/// `coarse` reads it; `sign` is the sign of `level` and
/// `signed` reads it; `history` sums every `level` it saw; `gated` doubles
/// `level` while `gate` is set. `runs` counts derived evaluations.
pub struct Ledger {
    pub level: NodeId,
    pub gate: NodeId,
    pub smooth: NodeId,
    pub coarse: NodeId,
    pub sign: NodeId,
    pub signed: NodeId,
    pub history: NodeId,
    pub gated: NodeId,
    runs: Arc<AtomicU64>,
}

impl Ledger {
    pub fn declare(graph: &mut Graph<u64, i64>) -> Self {
        let runs = Arc::new(AtomicU64::new(0));
        let tick = || {
            let runs = Arc::clone(&runs);
            move || runs.fetch_add(1, Ordering::Relaxed)
        };
        let level = graph.add_input(5).expect("level");
        let gate = graph.add_input(1).expect("gate");
        let run = tick();
        let smooth = Signal::<worth_signal::SignalFamily<u64, i64>>::derive(move |reads| {
            run();
            Ok(*reads.get(level)?)
        });
        let smooth = graph
            .add(smooth.within(|now: &i64, then: &i64| (now - then).abs() < 5))
            .expect("smooth");
        let run = tick();
        let coarse = graph
            .add(Signal::<worth_signal::SignalFamily<u64, i64>>::derive(
                move |reads| {
                    run();
                    Ok(*reads.get(smooth)?)
                },
            ))
            .expect("coarse");
        let run = tick();
        let sign = graph
            .add(Signal::<worth_signal::SignalFamily<u64, i64>>::derive(
                move |reads| {
                    run();
                    Ok(reads.get(level)?.signum())
                },
            ))
            .expect("sign");
        let run = tick();
        let signed = graph
            .add(Signal::<worth_signal::SignalFamily<u64, i64>>::derive(
                move |reads| {
                    run();
                    Ok(reads.get(sign)? * 100)
                },
            ))
            .expect("signed");
        let run = tick();
        let history = graph
            .add(Signal::<worth_signal::SignalFamily<u64, i64>>::history(
                move |reads, previous| {
                    run();
                    Ok(previous.copied().unwrap_or(0) + reads.get(level)?)
                },
            ))
            .expect("history");
        let run = tick();
        let gated = Signal::<worth_signal::SignalFamily<u64, i64>>::derive(move |reads| {
            run();
            Ok(reads.get(level)? * 2)
        });
        let gated = graph
            .add(gated.when(gate, |gate| *gate != 0))
            .expect("gated");
        Self {
            level,
            gate,
            smooth,
            coarse,
            sign,
            signed,
            history,
            gated,
            runs,
        }
    }

    pub fn nodes(&self) -> [NodeId; 8] {
        [
            self.level,
            self.gate,
            self.smooth,
            self.coarse,
            self.sign,
            self.signed,
            self.history,
            self.gated,
        ]
    }

    pub fn values(&self, graph: &Graph<u64, i64>) -> Vec<Option<i64>> {
        self.nodes()
            .iter()
            .map(|node| graph.peek(*node).expect("node").copied())
            .collect()
    }

    /// Computations run since last asked, including any a read of a node
    /// not yet settled interrupted.
    pub fn runs(&self) -> u64 {
        self.runs.swap(0, Ordering::Relaxed)
    }

    /// Sets `writes` in commit `seq`, settles, and counts the evaluations.
    pub fn step(&self, graph: &mut Graph<u64, i64>, seq: u64, writes: &[(NodeId, i64)]) -> u64 {
        set_inputs(graph, seq, writes);
        graph.settle_eager(&serial()).expect("settle");
        self.runs()
    }

    /// Commits that move every kind of remembered state: the first is
    /// beyond tolerance of the anchor 5 but not of the last output 8, so a
    /// reopen that lost the anchor would not move `smooth`'s tolerant stamp.
    pub fn steps(&self) -> Vec<Vec<(NodeId, i64)>> {
        vec![
            vec![(self.level, 11)],
            vec![(self.gate, 0)],
            vec![(self.level, 12)],
            vec![(self.gate, 1)],
            vec![(self.level, -3)],
        ]
    }
}

/// A ledger settled at 5, then moved to 8 at revision 1: within tolerance,
/// so `smooth` keeps its anchor 5 and `sign` cuts off.
pub fn exporting() -> (Graph<u64, i64>, Ledger) {
    let mut graph = Graph::new();
    let ledger = Ledger::declare(&mut graph);
    let report = graph.settle_eager(&serial()).expect("settle");
    assert_eq!(report.evaluated(), 6);
    ledger.runs();
    ledger.step(&mut graph, 1, &[(ledger.level, 8)]);
    assert_eq!(ledger.values(&graph)[2..4], [Some(8), Some(8)]);
    (graph, ledger)
}

#[test]
fn anchors_cutoffs_history_and_gates_survive_a_cold_reopen() {
    let (mut live, ledger) = exporting();
    let parts = live.export_settled();
    assert_eq!(parts.nodes.len(), 8);
    let mut cold = Graph::new();
    let reopened = Ledger::declare(&mut cold);
    cold.hydrate_settled(parts).expect("hydrate");
    let report = cold.settle_eager(&serial()).expect("settle");
    assert_eq!((report.evaluated(), reopened.runs()), (0, 0));
    assert_eq!(reopened.values(&cold), ledger.values(&live));
    // Each commit runs on both graphs; the reopened one recomputes exactly
    // what the live one does.
    for (at, writes) in ledger.steps().into_iter().enumerate() {
        let seq = at as u64 + 2;
        let runs = ledger.step(&mut live, seq, &writes);
        assert_eq!(reopened.step(&mut cold, seq, &writes), runs, "commit {seq}");
        assert_eq!(reopened.values(&cold), ledger.values(&live), "commit {seq}");
        let tolerant = |graph: &Graph<u64, i64>, smooth| {
            graph.explain(smooth).expect("explain").tolerant_changed_at
        };
        assert_eq!(
            tolerant(&cold, reopened.smooth),
            tolerant(&live, ledger.smooth),
            "commit {seq}"
        );
    }
}

#[test]
fn parts_no_graph_could_have_settled_are_refused_with_nothing_changed() {
    let (live, ledger) = exporting();
    let parts = live.export_settled();
    let at = |node: NodeId| {
        parts
            .nodes
            .iter()
            .position(|settled| settled.node == node)
            .expect("node")
    };
    let invalid = |node: NodeId| Err(Error::InvalidSettled { node });
    let [level, gate, _, _, sign, signed, history, gated] = ledger.nodes().map(at);
    type Corrupt = Box<dyn Fn(&mut SettledParts<u64, i64>)>;
    let cases: Vec<(Corrupt, Result<(), Error>)> = vec![
        (
            Box::new(move |p| p.nodes[level].value = None),
            invalid(ledger.level),
        ),
        (
            Box::new(move |p| p.nodes[gate].value = Some(0)),
            invalid(ledger.gated),
        ),
        (
            Box::new(move |p| {
                p.nodes[gated].reads.remove(0);
            }),
            invalid(ledger.gated),
        ),
        (
            Box::new(move |p| {
                let read = SettledRead::Node {
                    node: p.nodes[signed].node,
                    seen: p.nodes[signed].changed,
                    tolerant: false,
                };
                p.nodes[sign].reads = vec![read];
            }),
            invalid(ledger.sign),
        ),
        (
            Box::new(move |p| {
                p.nodes[history].shape = SettledShape::Derived {
                    mode: EvaluationMode::Fresh,
                }
            }),
            invalid(ledger.history),
        ),
    ];
    for (corrupt, refusal) in cases {
        let mut cold = Graph::new();
        Ledger::declare(&mut cold);
        let before = cold.export_settled();
        let mut bad = parts.clone();
        corrupt(&mut bad);
        assert_eq!(
            cold.hydrate_settled(bad),
            refusal.map_err(worth_signal::StoreFault::Domain)
        );
        assert_eq!(cold.export_settled(), before, "{refusal:?} left state");
        let report = cold.settle_eager(&serial()).expect("settle");
        assert_eq!(report.evaluated(), 6, "{refusal:?}");
    }
    // An input an evaluated node already read would leave it stale.
    let mut cold = Graph::new();
    let reopened = Ledger::declare(&mut cold);
    cold.settle_eager(&serial()).expect("settle");
    let mut inputs = parts.clone();
    inputs
        .nodes
        .retain(|settled| settled.shape == SettledShape::Input);
    assert_eq!(
        cold.hydrate_settled(inputs),
        invalid(reopened.level).map_err(worth_signal::StoreFault::Domain)
    );
    assert_eq!(cold.peek(reopened.level).expect("level"), Some(&5));
}
