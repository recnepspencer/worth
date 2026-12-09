//! The first memoized evaluation on a fork of a graph whose Tier-2 memo
//! holds many recipes. Recording its entry must copy one path of the memo,
//! never every recipe, so the cost stays flat as the recipes grow tenfold.

use std::num::NonZeroUsize;

use worth_signal::{Batch, FreshNode, Graph, NodeId, RecipeId, TierTwoCache};

use crate::{alone, optimized, per_run, serial, stamp, PerRun, RowGraph, RowReads};

/// `recipes` inputs, each read by a node memoized under its own recipe.
struct Recipes {
    graph: RowGraph,
    input: NodeId,
}

impl Recipes {
    fn new(recipes: u64) -> Self {
        let cache = TierTwoCache::new(NonZeroUsize::new(4).expect("nonzero"));
        let mut graph: RowGraph = Graph::with_cache(cache);
        let mut middle = None;
        for recipe in 0..recipes {
            let input = graph.add_input(recipe as i64).expect("input");
            let node = FreshNode::new(move |reads: &mut RowReads| Ok(reads.get(input)? * 2));
            graph
                .add(node.memoized(RecipeId::new(recipe)))
                .expect("memoized");
            if recipe == recipes / 2 {
                middle = Some(input);
            }
        }
        graph.settle_eager(&serial()).expect("settle");
        assert_eq!(graph.cache().expect("cache").len() as u64, recipes);
        Self {
            graph,
            input: middle.expect("middle"),
        }
    }

    /// A fork writing one input and settling its memoized reader, which
    /// records a new entry.
    fn first_write(&self) -> PerRun {
        let rounds = if optimized() { 500 } else { 3 };
        let work = serial();
        per_run(rounds, |_| {
            let mut fork = self.graph.clone();
            let mut batch = Batch::new();
            batch.set(self.input, -7);
            fork.commit(stamp(1), batch).expect("commit");
            let report = fork.settle_eager(&work).expect("settle");
            assert_eq!(report.evaluated(), 1);
        })
    }
}

#[test]
fn first_memo_write_on_a_fork_stays_flat_as_recipes_grow_tenfold() {
    let _alone = alone();
    let small = Recipes::new(1_000).first_write();
    let large = Recipes::new(10_000).first_write();
    eprintln!("fork+memo write 1k recipes:  {small:?}");
    eprintln!("fork+memo write 10k recipes: {large:?}");
    if optimized() {
        assert!(large.allocations * 4 <= small.allocations * 5);
        assert!(large.bytes * 4 <= small.bytes * 5);
    }
}
