//! Only pure (fresh) outputs are shared through the Tier-2 memo;
//! history-dependent outputs stay in the graph that produced them.

use std::num::NonZeroUsize;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::Arc;

use worth_signal::{
    AspectMask, Condition, EvaluationMode, FreshNode, Graph, HistoryNode, NodeId, Reading,
    RecipeId, TierTwoCache,
};

use crate::{over_cells, serial, set_inputs, Cell, CellGraph, Table};

const DOUBLE: RecipeId = RecipeId::new(1);

/// An input and a memoized node doubling it, counting real evaluations.
fn doubling(graph: &mut Graph<u64, i64>, value: i64) -> (NodeId, NodeId, Arc<AtomicUsize>) {
    let input = graph.add_input(value).expect("input");
    let runs = Arc::new(AtomicUsize::new(0));
    let counter = Arc::clone(&runs);
    let doubled = FreshNode::new(move |reads| {
        counter.fetch_add(1, Ordering::Relaxed);
        Ok(reads.get(input)? * 2)
    });
    let doubled = graph.add(doubled.memoized(DOUBLE)).expect("doubled");
    (input, doubled, runs)
}

#[test]
fn second_graph_reuses_a_pure_output_for_equal_reads_and_recomputes_otherwise() {
    let mut first: Graph<u64, i64> =
        Graph::with_cache(TierTwoCache::new(NonZeroUsize::new(4).expect("nonzero")));
    let (_, _, first_runs) = doubling(&mut first, 5);
    first.settle_eager(&serial()).expect("settle");
    assert_eq!(first_runs.load(Ordering::Relaxed), 1);
    assert_eq!(first.cache().expect("cache").len(), 1);

    let mut second = Graph::with_cache(first.cache().expect("cache").clone());
    let (input, doubled, runs) = doubling(&mut second, 5);
    let report = second.settle_eager(&serial()).expect("settle");
    assert_eq!((report.memo_hits(), report.evaluated()), (1, 0));
    assert_eq!(
        (
            runs.load(Ordering::Relaxed),
            second.peek(doubled).expect("peek")
        ),
        (0, Some(&10))
    );

    set_inputs(&mut second, 1, &[(input, 6)]);
    assert_eq!(
        second.settle_eager(&serial()).expect("settle").evaluated(),
        1
    );
    assert_eq!(second.peek(doubled).expect("peek"), Some(&12));
    set_inputs(&mut second, 2, &[(input, 5)]);
    assert_eq!(
        second.settle_eager(&serial()).expect("settle").memo_hits(),
        1
    );
    assert_eq!(
        (
            runs.load(Ordering::Relaxed),
            second.peek(doubled).expect("peek")
        ),
        (1, Some(&10))
    );
    assert_eq!(
        first.cache().expect("cache").len(),
        1,
        "a copy of the memo never writes back"
    );
}

#[test]
fn memo_keeps_only_the_newest_entries_of_each_recipe() {
    let mut graph: Graph<u64, i64> =
        Graph::with_cache(TierTwoCache::new(NonZeroUsize::new(2).expect("nonzero")));
    let (input, _, runs) = doubling(&mut graph, 0);
    graph.settle_eager(&serial()).expect("settle");
    for seq in 1..=3 {
        set_inputs(&mut graph, seq, &[(input, seq as i64)]);
        graph.settle_eager(&serial()).expect("settle");
    }
    assert_eq!(graph.cache().expect("cache").len(), 2);
    set_inputs(&mut graph, 4, &[(input, 0)]);
    assert_eq!(
        graph.settle_eager(&serial()).expect("settle").evaluated(),
        1,
        "the oldest entry was evicted"
    );
    assert_eq!(runs.load(Ordering::Relaxed), 5);
}

#[test]
fn history_dependent_outputs_never_enter_the_memo() {
    let mut graph: Graph<u64, i64> =
        Graph::with_cache(TierTwoCache::new(NonZeroUsize::new(4).expect("nonzero")));
    let input = graph.add_input(1).expect("input");
    let total = graph
        .add(HistoryNode::new(move |reads, previous| {
            Ok(previous.copied().unwrap_or(0) + reads.get(input)?)
        }))
        .expect("total");
    graph.settle_eager(&serial()).expect("settle");
    set_inputs(&mut graph, 1, &[(input, 2)]);
    graph.settle_eager(&serial()).expect("settle");

    assert_eq!(graph.peek(total).expect("peek"), Some(&3));
    assert_eq!(
        graph.mode(total).expect("mode"),
        Some(EvaluationMode::HistoryDependent)
    );
    assert_eq!(graph.mode(input).expect("mode"), None);
    assert!(graph.cache().expect("cache").is_empty());

    // A fork carries the accumulated history; it is not recomputed.
    let mut fork = graph.clone();
    set_inputs(&mut fork, 2, &[(input, 10)]);
    fork.settle_eager(&serial()).expect("settle");
    assert_eq!(
        (
            fork.peek(total).expect("peek"),
            graph.peek(total).expect("peek")
        ),
        (Some(&13), Some(&3))
    );
}

const SUM: RecipeId = RecipeId::new(2);

/// Rows `writes` committed at stamp 1, and a memoized node summing keys 1..=2.
fn summing(
    cache: TierTwoCache<u64, i64, Cell>,
    writes: &[(u64, i64)],
) -> (CellGraph, NodeId, Table) {
    let mut graph = CellGraph::with_cache(cache);
    let mut table = Table::new(&mut graph);
    let rows = table.source;
    let sum = over_cells(move |reads| {
        let mut total = 0;
        reads.scan(rows, &1..=&2, |_, row| total += row.value)?;
        Ok(total)
    });
    let sum = graph.add(sum.memoized(SUM)).expect("sum");
    for (key, value) in writes {
        table.put(*key, *value, AspectMask::ALL);
    }
    table.commit(&mut graph, 1).expect("commit");
    graph.settle_eager(&serial()).expect("settle");
    (graph, sum, table)
}

fn cell_cache() -> TierTwoCache<u64, i64, Cell> {
    TierTwoCache::new(NonZeroUsize::new(4).expect("nonzero"))
}

fn cache() -> TierTwoCache<u64, i64> {
    TierTwoCache::new(NonZeroUsize::new(4).expect("nonzero"))
}

/// Two graphs whose scanned ranges have equal row counts and newest stamps
/// but different rows: a range summary does not identify content across
/// graphs, so the memo must never answer one scan with the other's output.
#[test]
fn shared_memo_never_answers_a_scan_over_different_rows_with_an_equal_summary() {
    let (first, _, _) = summing(cell_cache(), &[(1, 10)]);
    let (second, sum, _) = summing(first.cache().expect("cache").clone(), &[(1, 20)]);
    assert_eq!(second.peek(sum).expect("peek"), Some(&20));
}

/// Two graphs with one history that then remove different rows in the same
/// commit are left with equal range summaries over different rows.
#[test]
fn graphs_removing_different_rows_never_share_a_memoized_scan() {
    let (mut first, _, mut rows) = summing(cell_cache(), &[(1, 10), (2, 20)]);
    rows.remove(1).commit(&mut first, 2).expect("commit");
    first.settle_eager(&serial()).expect("settle");

    let (mut second, sum, mut rows) =
        summing(first.cache().expect("cache").clone(), &[(1, 10), (2, 20)]);
    rows.remove(2).commit(&mut second, 2).expect("commit");
    second.settle_eager(&serial()).expect("settle");
    assert_eq!(second.peek(sum).expect("peek"), Some(&10));
}

/// A memoized node gated by `When` records its gate once, also on a memo
/// hit, and a node sharing its recipe under another gate never inherits it.
#[test]
fn memoized_when_gated_node_records_its_gate_once_and_never_lends_it() {
    let mut graph: Graph<u64, i64> = Graph::with_cache(cache());
    let input = graph.add_input(3).expect("input");
    let gated = |graph: &mut Graph<u64, i64>| {
        let flag = graph.add_input(1).expect("flag");
        let node = FreshNode::new(move |reads| Ok(reads.get(input)? * 2)).memoized(DOUBLE);
        let node = graph
            .add(node.gated(Condition::When {
                node: flag,
                holds: |on| *on == 1,
            }))
            .expect("gated");
        (flag, node)
    };
    let (first_flag, first) = gated(&mut graph);
    graph.settle_eager(&serial()).expect("settle");
    let (second_flag, second) = gated(&mut graph);
    assert_eq!(
        graph.settle_eager(&serial()).expect("settle").memo_hits(),
        1
    );

    let read_nodes = |graph: &Graph<u64, i64>, node| -> Vec<NodeId> {
        let explained = graph.explain(node).expect("explain");
        explained
            .readings
            .iter()
            .map(|reading| match reading {
                Reading::Node { node, .. } => *node,
                other @ (Reading::Row { .. } | Reading::Range { .. }) => {
                    panic!("unexpected reading {other:?}")
                }
            })
            .collect()
    };
    assert_eq!(read_nodes(&graph, first), [first_flag, input]);
    assert_eq!(read_nodes(&graph, second), [second_flag, input]);
    assert_eq!(graph.peek(second).expect("peek"), Some(&6));
}
