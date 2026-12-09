//! Nodes leaving a graph: a removal invalidates exactly the nodes that
//! read the removed one, ends its obligation and waits, refuses its id from
//! then on even once its slot is reused, and never reaches a fork.

use std::num::NonZeroUsize;
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::Arc;

use worth_signal::{
    AspectMask, AsyncPolicy, Batch, Command, Error, FreshNode, Graph, NodeId, RecipeId,
    TierTwoCache,
};

use crate::{over_cells, serial, stamp, CellGraph, Fetch, Table};

/// Inputs `flag` and `base`, `doubled = 2 * base`, `shown` reading
/// `doubled` while `flag` is set and `base` otherwise, and an unrelated
/// `other`. `runs` counts evaluations of `shown`.
struct Chain {
    graph: Graph<u64, i64>,
    flag: NodeId,
    base: NodeId,
    doubled: NodeId,
    shown: NodeId,
    other: NodeId,
    runs: Arc<AtomicU64>,
}

impl Chain {
    fn new() -> Self {
        let mut graph = Graph::new();
        let flag = graph.add_input(1).expect("flag");
        let base = graph.add_input(5).expect("base");
        let doubled = graph
            .add(FreshNode::new(move |reads| Ok(reads.get(base)? * 2)))
            .expect("doubled");
        let runs = Arc::new(AtomicU64::new(0));
        let counted = Arc::clone(&runs);
        let shown = graph
            .add(FreshNode::new(move |reads| {
                counted.fetch_add(1, Ordering::Relaxed);
                match *reads.get(flag)? {
                    0 => Ok(*reads.get(base)?),
                    _ => Ok(*reads.get(doubled)?),
                }
            }))
            .expect("shown");
        let other = graph
            .add(FreshNode::new(move |reads| Ok(reads.get(base)? + 100)))
            .expect("other");
        graph.settle_eager(&serial()).expect("settle");
        Self {
            graph,
            flag,
            base,
            doubled,
            shown,
            other,
            runs,
        }
    }

    fn runs(&self) -> u64 {
        self.runs.load(Ordering::Relaxed)
    }
}

#[test]
fn a_removal_invalidates_exactly_its_readers_and_refuses_its_id() {
    let mut chain = Chain::new();
    assert_eq!(chain.graph.peek(chain.shown).expect("shown"), Some(&10));
    let before = chain.runs();
    let mut batch = Batch::new();
    batch.set(chain.flag, 0).remove(chain.doubled);
    let invalidation = chain.graph.commit(stamp(1), batch).expect("remove");
    assert_eq!(invalidation.entered(), [chain.shown]);
    let report = chain.graph.settle_eager(&serial()).expect("settle");
    assert_eq!((report.evaluated(), chain.runs() - before), (1, 1));
    assert_eq!(chain.graph.peek(chain.shown).expect("shown"), Some(&5));
    assert_eq!(chain.graph.peek(chain.other).expect("other"), Some(&105));
    assert_eq!(chain.graph.len(), 4);
    let refused = Err(Error::UnknownNode {
        node: chain.doubled,
    });
    assert_eq!(chain.graph.peek(chain.doubled), refused);
    assert_eq!(chain.graph.is_current(chain.doubled), refused.map(|_| true));
    let mut again = Batch::new();
    again.remove(chain.doubled);
    assert_eq!(
        chain.graph.commit(stamp(2), again).map(|_| ()),
        refused.map(|_| ())
    );
    // The base no longer reaches the removed node.
    let mut batch = Batch::new();
    batch.set(chain.base, 6);
    let mut entered = chain
        .graph
        .commit(stamp(2), batch)
        .expect("commit")
        .entered()
        .to_vec();
    entered.sort();
    assert_eq!(entered, [chain.shown, chain.other]);
}

#[test]
fn a_reader_still_reading_a_removed_node_is_refused_and_the_graph_kept() {
    let mut chain = Chain::new();
    let mut batch = Batch::new();
    batch.remove(chain.doubled);
    chain.graph.commit(stamp(1), batch).expect("remove");
    let refused = chain.graph.settle_eager(&serial()).map(|_| ());
    assert_eq!(
        refused,
        Err(Error::UnknownNode {
            node: chain.doubled
        })
    );
    assert_eq!(chain.graph.is_current(chain.shown), Ok(false));
    assert_eq!(chain.graph.peek(chain.shown).expect("shown"), Some(&10));
    let mut batch = Batch::new();
    batch.set(chain.flag, 0);
    chain.graph.commit(stamp(2), batch).expect("commit");
    chain.graph.settle_eager(&serial()).expect("settle");
    assert_eq!(chain.graph.peek(chain.shown).expect("shown"), Some(&5));
}

#[test]
fn a_reused_slot_takes_a_new_id_and_the_old_one_stays_refused() {
    let mut chain = Chain::new();
    let mut batch = Batch::new();
    batch.set(chain.flag, 0).remove(chain.doubled);
    chain.graph.commit(stamp(1), batch).expect("remove");
    let base = chain.base;
    let tripled = chain
        .graph
        .add(FreshNode::new(move |reads| Ok(reads.get(base)? * 3)))
        .expect("tripled");
    assert_ne!(tripled, chain.doubled);
    assert_eq!(tripled.to_string(), "node 2 (reuse 1)");
    assert_eq!(chain.doubled.to_string(), "node 2");
    chain.graph.settle_eager(&serial()).expect("settle");
    assert_eq!(chain.graph.peek(tripled).expect("tripled"), Some(&15));
    let refused = Err(Error::UnknownNode {
        node: chain.doubled,
    });
    assert_eq!(chain.graph.peek(chain.doubled), refused);
    assert_eq!(chain.graph.len(), 5);
}

#[test]
fn a_removal_or_reuse_on_one_fork_never_reaches_the_other() {
    let mut left = Chain::new();
    let mut right = left.graph.clone();
    let mut batch = Batch::new();
    batch.set(left.flag, 0).remove(left.doubled);
    left.graph.commit(stamp(1), batch).expect("remove");
    let base = left.base;
    let reused = left
        .graph
        .add(FreshNode::new(move |reads| Ok(reads.get(base)? - 1)))
        .expect("reused");
    left.graph.settle_eager(&serial()).expect("settle");
    assert_eq!(left.graph.peek(reused).expect("reused"), Some(&4));
    // The fork kept the node, its reads and its readers.
    assert_eq!(right.peek(left.doubled).expect("kept"), Some(&10));
    assert_eq!(right.peek(reused), Err(Error::UnknownNode { node: reused }));
    let mut batch = Batch::new();
    batch.set(left.base, 7);
    let mut entered = right
        .commit(stamp(1), batch)
        .expect("commit")
        .entered()
        .to_vec();
    entered.sort();
    assert_eq!(entered, [left.doubled, left.shown, left.other]);
    right.settle_eager(&serial()).expect("settle");
    assert_eq!(right.peek(left.shown).expect("shown"), Some(&14));
    assert_eq!((left.graph.len(), right.len()), (5, 5));
    // A node declared on the fork stays there too.
    let added = right
        .add(FreshNode::new(move |reads| Ok(*reads.get(base)?)))
        .expect("added");
    assert_eq!(
        left.graph.peek(added),
        Err(Error::UnknownNode { node: added })
    );
}

#[test]
fn removing_an_async_node_cancels_the_attempt_its_host_was_told_to_start() {
    let mut f = Fetch::new(AsyncPolicy::once(), 1);
    assert_eq!(f.first, [f.start(0, 1)]);
    let mut batch = Batch::new();
    batch.set(f.flags[0], 0).remove(f.fetch);
    assert_eq!(f.commit(batch).expect("remove"), [f.cancel(0)]);
    assert_eq!(f.shown(0), 0);
    assert!(f.graph.export_obligations().is_empty());
    let late = f
        .complete(0, worth_signal::Completion::Succeeded(9))
        .map(|_| ());
    assert_eq!(late, Err(Error::UnknownNode { node: f.fetch }));
}

#[test]
fn removing_an_async_node_before_its_start_is_reported_owes_the_host_nothing() {
    let mut f = Fetch::declare(AsyncPolicy::once(), 1);
    // Settling on demand owes the start to the next eager settlement.
    f.graph.get(f.readers[0], &serial()).expect("get");
    let mut batch = Batch::new();
    batch.set(f.flags[0], 0).remove(f.fetch);
    let commands = f.commit(batch).expect("remove");
    assert!(
        commands.iter().all(|command| !matches!(command,
            Command::Start { node, .. } | Command::Cancel { node, .. } if *node == f.fetch)),
        "{commands:?}"
    );
}

#[test]
fn removing_the_last_waiter_releases_its_wait() {
    let mut f = Fetch::new(AsyncPolicy::once(), 1);
    let mut batch = Batch::new();
    batch.remove(f.readers[0]);
    assert_eq!(f.commit(batch).expect("remove"), [f.cancel(0)]);
    assert!(f.obligation().waiters.is_empty());
}

#[test]
fn a_removed_row_reader_leaves_no_index_behind() {
    let mut graph = CellGraph::new();
    let mut rows = Table::new(&mut graph);
    let source = rows.source;
    let reader = graph
        .add(over_cells(move |reads| {
            Ok(reads
                .row(source, &3, AspectMask::ALL)?
                .map_or(-1, |row| row.value))
        }))
        .expect("reader");
    let watcher = graph
        .add(over_cells(move |reads| Ok(reads.get(reader)? + 1)))
        .expect("watcher");
    rows.put(3, 1, AspectMask::ALL)
        .commit(&mut graph, 1)
        .expect("rows");
    graph.settle_eager(&serial()).expect("settle");
    let mut batch = Batch::new();
    batch.remove(reader).remove(watcher);
    graph.commit(stamp(2), batch).expect("remove");
    assert!(graph.is_empty());
    let entered = rows
        .put(3, 2, AspectMask::ALL)
        .commit(&mut graph, 3)
        .expect("rows");
    assert!(entered.entered().is_empty());
    let reborn = graph
        .add(over_cells(move |reads| {
            Ok(reads
                .row(source, &4, AspectMask::ALL)?
                .map_or(-1, |row| row.value))
        }))
        .expect("reborn");
    graph.settle_eager(&serial()).expect("settle");
    let entered = rows
        .put(4, 8, AspectMask::ALL)
        .commit(&mut graph, 4)
        .expect("rows");
    assert_eq!(entered.entered(), [reborn]);
}

#[test]
fn a_memo_entry_never_takes_a_reused_slot_for_the_removed_node_it_read() {
    let cache = TierTwoCache::new(NonZeroUsize::new(4).expect("nonzero"));
    let mut graph: Graph<u64, i64> = Graph::with_cache(cache);
    let a = graph.add_input(5).expect("a");
    let m = graph
        .add(FreshNode::new(move |reads| Ok(reads.get(a)? * 2)).memoized(RecipeId::new(7)))
        .expect("m");
    graph.settle_eager(&serial()).expect("settle");
    assert_eq!(graph.peek(m).expect("m"), Some(&10));
    let mut batch = Batch::new();
    batch.remove(a);
    graph.commit(stamp(1), batch).expect("remove");
    // Same slot, same value: only the generation tells them apart.
    let b = graph.add_input(5).expect("b");
    assert_eq!(b.to_string(), "node 0 (reuse 1)");
    let refused = graph.settle_eager(&serial()).map(|_| ());
    assert_eq!(refused, Err(Error::UnknownNode { node: a }));
    assert_eq!(graph.is_current(m), Ok(false));
}
