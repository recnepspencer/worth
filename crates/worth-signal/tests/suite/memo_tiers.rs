//! Only pure (fresh) outputs are shared through the Tier-2 memo;
//! history-dependent outputs stay in the graph that produced them.

use std::num::NonZeroUsize;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::Arc;

use worth_signal::{EvaluationMode, FreshNode, Graph, HistoryNode, NodeId, RecipeId, TierTwoCache};

use crate::{serial, set_inputs};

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
