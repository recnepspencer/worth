//! Settlement under the policy matrix. Each call runs on three O(1) forks
//! of the graph — `Serial`, `Automatic(2)`, `Automatic(4)` — and requires
//! identical results, ledgers, stops and node snapshots before adopting
//! the serial graph.

use std::num::NonZeroUsize;

use dst_court::{Fault, Rng, Trace};
use worth_exec::{CancellationSource, ExecutionBudget, ExecutionRequestPolicy, Work, WorkLedger};
use worth_signal::{Explanation, SettleReport, TierTwoCache};

use super::formula::{node, GraphError};
use super::{Fork, SignalGraph, Spec};

type Snapshot = Vec<(
    usize,
    Result<Option<i64>, GraphError>,
    Result<bool, GraphError>,
    Result<Explanation<u64>, GraphError>,
)>;
type Outcome = (
    Result<SettleReport<i64>, GraphError>,
    WorkLedger,
    Snapshot,
    Result<(), worth_exec::Error>,
);

pub fn policies() -> [ExecutionRequestPolicy; 3] {
    let automatic = |n| ExecutionRequestPolicy::Automatic(NonZeroUsize::new(n).expect("non-zero"));
    [ExecutionRequestPolicy::Serial, automatic(2), automatic(4)]
}

fn snapshot(fork: &Fork, graph: &SignalGraph) -> Snapshot {
    fork.live()
        .into_iter()
        .map(|i| {
            let id = fork.nodes[i].as_ref().expect("live").0;
            (
                i,
                graph.peek(id).map(|v| v.copied()),
                graph.is_current(id),
                graph.explain(id),
            )
        })
        .collect()
}

/// Runs `settle` under every policy, asserts they agree, adopts the
/// serial result and returns it with the snapshot taken before.
fn matrix(
    fork: &mut Fork,
    budget: ExecutionBudget,
    cancel: bool,
    settle: impl Fn(&mut SignalGraph, &Work) -> Result<SettleReport<i64>, GraphError>,
) -> (Result<SettleReport<i64>, GraphError>, Snapshot) {
    let before = snapshot(fork, &fork.graph);
    let mut serial: Option<(Outcome, SignalGraph)> = None;
    for policy in policies() {
        let mut graph = fork.graph.clone();
        let source = CancellationSource::new();
        if cancel {
            source.cancel();
        }
        let work = Work::new(policy, budget, source.token());
        let result = settle(&mut graph, &work);
        let outcome = (
            result,
            work.ledger(),
            snapshot(fork, &graph),
            work.check_stop(),
        );
        match &serial {
            None => serial = Some((outcome, graph)),
            Some((want, _)) => assert!(
                outcome == *want,
                "{policy:?} diverged from Serial:\n{outcome:?}\nvs\n{want:?}"
            ),
        }
    }
    let ((result, _, after, _), graph) = serial.expect("three policies ran");
    fork.graph = graph;
    fork.expect = after
        .iter()
        .filter_map(|(i, v, _, _)| (*v).ok().map(|v| (*i, v)))
        .collect();
    (result, before)
}

/// A full settlement; every live node must then equal its cold value.
pub fn unlimited(fork: &mut Fork, trace: &mut Trace) {
    let (result, _) = matrix(fork, ExecutionBudget::UNLIMITED, false, |g, w| {
        g.settle_eager(w)
    });
    let report = result.expect("an unlimited settlement over healthy rows succeeds");
    trace.note(format_args!(
        "evaluated={} cut_off={} memo_hits={}",
        report.evaluated(),
        report.cut_off(),
        report.memo_hits()
    ));
    check_cold(fork);
}

pub fn check_cold(fork: &Fork) {
    for (index, value) in fork.cold() {
        let id = fork.nodes[index].as_ref().expect("live").0;
        assert_eq!(
            fork.graph.peek(id),
            Ok(Some(&value)),
            "node #{index}: incremental value equals a cold recomputation"
        );
        assert_eq!(
            fork.graph.is_current(id),
            Ok(true),
            "node #{index} is current after settlement"
        );
    }
}

pub fn budgeted(fork: &mut Fork, rng: &mut Rng, step: usize, trace: &mut Trace) {
    let units = rng.range(0, 10);
    trace.op(step, format_args!("settle under a {units}-unit budget"));
    let (result, _) = matrix(
        fork,
        ExecutionBudget::new(Some(units), None),
        false,
        |g, w| g.settle_eager(w),
    );
    match result {
        Ok(_) => check_cold(fork),
        Err(GraphError::Work(worth_exec::Error::WorkCeilingReached { ceiling })) => {
            assert_eq!(ceiling, units)
        }
        Err(other) => panic!("a budgeted settlement refused with {other:?}"),
    }
}

pub fn nested(fork: &mut Fork, rng: &mut Rng, step: usize, trace: &mut Trace) {
    let units = rng.range(0, 10);
    trace.op(
        step,
        format_args!("settle inside a nested {units}-unit scope"),
    );
    let (result, _) = matrix(fork, ExecutionBudget::UNLIMITED, false, |g, w| {
        let inner = w.nested(ExecutionBudget::new(Some(units), None), |piece| {
            g.settle_eager(piece)
        });
        assert_eq!(
            w.check_stop(),
            Ok(()),
            "a nested stop leaves the request running"
        );
        inner
    });
    match result {
        Ok(_) => check_cold(fork),
        Err(GraphError::Work(worth_exec::Error::NestedBudgetExceeded(_))) => {}
        Err(other) => panic!("a nested settlement refused with {other:?}"),
    }
}

pub fn cancelled(fork: &mut Fork, step: usize, trace: &mut Trace) {
    trace.op(step, "settle with a cancelled request");
    let (result, before) = matrix(fork, ExecutionBudget::UNLIMITED, true, |g, w| {
        g.settle_eager(w)
    });
    match result {
        Ok(_) => check_cold(fork),
        Err(GraphError::Work(worth_exec::Error::Cancelled)) => assert!(
            snapshot(fork, &fork.graph) == before,
            "a cancelled request settles nothing"
        ),
        Err(other) => panic!("a cancelled settlement refused with {other:?}"),
    }
}

/// A poisoned row page: the settlement refuses whole with `SourceRead`,
/// leaving every node exactly as before, then settles once healed.
pub fn faulted(fork: &mut Fork, rng: &mut Rng, step: usize, trace: &mut Trace) {
    let store = fork.rows.store().clone();
    let pages = store.pages();
    let page = match fork.rows.root_handle() {
        Some(root) if rng.chance(1, 2) => *root,
        _ => *rng.pick(&pages).expect("a pick from a non-empty pool"),
    };
    trace.op(step, format_args!("settle with row page {page:?} poisoned"));
    let before = snapshot(fork, &fork.graph);
    store.poison(page);
    let (result, _) = matrix(fork, ExecutionBudget::UNLIMITED, false, |g, w| {
        g.settle_eager(w)
    });
    store.heal();
    match result {
        Ok(_) => check_cold(fork),
        Err(GraphError::SourceRead(Fault::Injected)) => {
            assert!(
                snapshot(fork, &fork.graph) == before,
                "a failed row read commits no partial or derived value"
            );
            unlimited(fork, trace);
        }
        Err(other) => panic!("a faulted settlement refused with {other:?}"),
    }
}

/// Exported settled state hydrates a freshly declared twin that then
/// serves every value without re-deriving it wrongly.
pub fn hydrated(fork: &mut Fork, step: usize, trace: &mut Trace) {
    trace.op(
        step,
        format_args!(
            "export settled state and hydrate a fresh graph (pristine={})",
            fork.pristine
        ),
    );
    unlimited(fork, trace);
    if !fork.pristine {
        return;
    }
    let mut twin =
        SignalGraph::with_cache(TierTwoCache::new(NonZeroUsize::new(8).expect("non-zero")));
    let inputs: Vec<i64> = fork
        .nodes
        .iter()
        .flatten()
        .filter_map(|(_, s)| match s {
            Spec::Input(v) => Some(*v),
            _ => None,
        })
        .collect();
    for value in inputs {
        twin.add_input(value).expect("input");
    }
    twin.commit(fork.graph.revision(), worth_signal::Batch::new())
        .expect("revision");
    twin.aspect(worth_id::SchemaAspectId::new(1))
        .expect("aspect");
    twin.add_source(fork.rows.clone()).expect("source");
    let ids = fork.ids();
    for (id, spec) in fork.nodes.iter().flatten() {
        if let Spec::Derived(formula, memo) = spec {
            let declared = twin
                .add(node(
                    formula.clone(),
                    ids.clone(),
                    fork.source,
                    fork.aspect,
                    *memo,
                ))
                .expect("declare");
            assert_eq!(declared, *id, "declaration order reproduces ids");
        }
    }
    twin.hydrate_settled(fork.graph.export_settled())
        .expect("settled parts of an identical declaration hydrate");
    for index in fork.live() {
        let id = fork.nodes[index].as_ref().expect("live").0;
        assert_eq!(
            twin.peek(id),
            fork.graph.peek(id),
            "node #{index} hydrates with its settled value"
        );
    }
    let work = Work::new(
        ExecutionRequestPolicy::Serial,
        ExecutionBudget::UNLIMITED,
        CancellationSource::new().token(),
    );
    let report = twin.settle_eager(&work).expect("a hydrated graph settles");
    assert_eq!(report.evaluated(), 0, "a hydrated graph is already current");
    let original = std::mem::replace(&mut fork.graph, twin);
    check_cold(fork);
    fork.graph = original;
}

/// Each fork still shows what its own last settlement produced.
pub fn check_settled_values(fork: &Fork, what: &str) {
    for (index, value) in &fork.expect {
        if let Some((id, _)) = &fork.nodes[*index] {
            assert_eq!(
                fork.graph.peek(*id),
                Ok(value.as_ref()),
                "{what}: node #{index} keeps its settled value"
            );
        }
    }
}
