//! A failed row read in a wave refuses the settlement before anything of
//! the wave applies. Here `branch` comes first in the wave and, once its
//! flag flips, newly reads a lazy node and `reader`; `reader`, later in the
//! same wave, fails its row read. Pulling `branch` would settle the lazy
//! node and re-read `reader`'s row, so a failure seen only after that pull
//! could be retried away, or masked by work running out with the lazy node
//! already settled.

use std::sync::{Arc, OnceLock};

use worth_exec::{CancellationSource, ExecutionBudget, ExecutionRequestPolicy, Work};
use worth_ptree::{Edit, PTree};
use worth_signal::{AspectMask, Batch, Error, NodeId, RowChange, SourceId};

use super::storage_faults::{cold, fresh, value, Faulty, FaultyGraph, Injected, Rows};
use crate::{policies, serial, stamp, Cell};

const KEY: u64 = 5;

struct Wave {
    graph: FaultyGraph,
    store: Faulty,
    nodes: [NodeId; 3],
}

fn snapshot(
    source: SourceId,
    rows: &Rows,
    seq: u64,
    value: i64,
) -> (Rows, Batch<u64, i64, Cell, Faulty>) {
    let edit = Edit::Put(
        KEY,
        Cell {
            value,
            stamp: stamp(seq),
        },
    );
    let rows = cold(&rows.edit_batch(vec![edit]).expect("edit"));
    let mut batch = Batch::new();
    let written = RowChange::Written {
        key: KEY,
        aspects: AspectMask::ALL,
    };
    batch.rows(source, rows.clone(), [written]);
    (rows, batch)
}

/// Settled with the flag down, then committed with the flag up and the row
/// rewritten; the wave is `[branch, reader]`.
fn wave() -> Wave {
    let store = Faulty::new();
    let mut graph = FaultyGraph::new();
    let rows = PTree::new(store.clone());
    let source = graph.add_source(rows.clone()).expect("source");
    let flag = graph.add_input(0).expect("flag");
    let lazy = graph
        .add(fresh(move |reads| Ok(*reads.get(flag)? * 10)).lazy())
        .expect("lazy");
    let later: Arc<OnceLock<NodeId>> = Arc::default();
    let reader_id = Arc::clone(&later);
    let branch = graph
        .add(fresh(move |reads| match *reads.get(flag)? {
            0 => Ok(0),
            _ => Ok(*reads.get(lazy)? + *reads.get(*reader_id.get().expect("reader"))?),
        }))
        .expect("branch");
    let reader = graph
        .add(fresh(move |reads| value(reads, source, KEY)))
        .expect("reader");
    later.set(reader).expect("set once");
    let (rows, batch) = snapshot(source, &rows, 1, 1);
    graph.commit(stamp(1), batch).expect("commit");
    graph.settle_eager(&serial()).expect("settle");
    let (_, mut batch) = snapshot(source, &rows, 2, 7);
    batch.set(flag, 1);
    graph.commit(stamp(2), batch).expect("commit");
    Wave {
        graph,
        store,
        nodes: [lazy, branch, reader],
    }
}

impl Wave {
    fn observed(&self) -> Vec<String> {
        let graph = &self.graph;
        let mut seen = vec![format!("{:?}", graph.revision())];
        for node in self.nodes {
            seen.push(format!(
                "{:?} {:?} {:?}",
                graph.peek(node),
                graph.is_current(node),
                graph.explain(node)
            ));
        }
        seen
    }
}

fn budgeted(policy: ExecutionRequestPolicy, units: u64) -> Work {
    let budget = ExecutionBudget::new(Some(units), None);
    Work::new(policy, budget, CancellationSource::new().token())
}

#[test]
fn failed_read_later_in_a_wave_refuses_before_an_earlier_pull_retries_it() {
    for policy in policies() {
        let mut wave = wave();
        let before = wave.observed();
        let loads = wave.store.loads();
        let mut oracle = wave.graph.clone();
        oracle
            .settle_eager(&crate::work(policy))
            .expect("unfaulted settle");
        let needed = wave.store.loads() - loads;
        assert!(needed >= 2, "{policy:?}: {needed} loads");
        for (allowed, every_later) in (0..needed).flat_map(|at| [(at, false), (at, true)]) {
            wave.store.fail_after(allowed, every_later);
            let settled = wave.graph.settle_eager(&crate::work(policy));
            wave.store.heal();
            let fault = format!("{policy:?} load {allowed}, every later: {every_later}");
            assert!(
                matches!(settled, Err(Error::SourceRead(Injected))),
                "{fault}: {settled:?}"
            );
            assert_eq!(wave.observed(), before, "{fault}");
        }
        wave.graph
            .settle_eager(&crate::work(policy))
            .expect("settle after recovery");
        assert_eq!(wave.graph.peek(wave.nodes[1]).expect("peek"), Some(&17));
        assert_eq!(oracle.peek(wave.nodes[1]).expect("peek"), Some(&17));
    }
}

#[test]
fn failed_read_in_a_wave_is_not_masked_by_work_running_out() {
    for policy in [ExecutionRequestPolicy::Serial, policies()[1]] {
        for units in 1..=8 {
            let mut wave = wave();
            let before = wave.observed();
            wave.store.fail_after(0, true);
            let settled = wave.graph.settle_eager(&budgeted(policy, units));
            wave.store.heal();
            let case = format!("{policy:?} with {units} units: {settled:?}");
            match units {
                1 => assert!(matches!(settled, Err(Error::Work(_))), "{case}"),
                _ => assert!(
                    matches!(settled, Err(Error::SourceRead(Injected))),
                    "{case}"
                ),
            }
            assert_eq!(wave.observed(), before, "{case}");
        }
    }
}
