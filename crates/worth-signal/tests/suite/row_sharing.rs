//! The graph keeps no copy of the caller's rows: a source is the store's own
//! tree, shared by an O(1) clone. Committing a snapshot and settling the
//! nodes that read it copies no row, whatever reads or forks it; only a
//! memoized evaluation keeps a copy, of the rows it read, to compare later.

use std::num::NonZeroUsize;
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::Arc;

use worth_exec::ExecutionRequestPolicy;
use worth_id::Stamp;
use worth_ptree::{CountAndMaxStamp, Edit, HeapNodeStore, PTree, Stamped};
use worth_signal::{
    AspectMask, Batch, FreshNode, Graph, NodeId, Pending, Reads, RecipeId, RowChange, SourceId,
    TierTwoCache,
};

use crate::{policies, stamp, work};

const ROWS: u64 = 5_000;
const READERS: u64 = 40;
const BANDS: u64 = 10;

/// A row that counts every copy made of it.
#[derive(Debug)]
struct Counted {
    value: i64,
    stamp: Stamp,
    copies: Arc<AtomicU64>,
}

impl Clone for Counted {
    fn clone(&self) -> Self {
        self.copies.fetch_add(1, Ordering::Relaxed);
        Self {
            value: self.value,
            stamp: self.stamp,
            copies: Arc::clone(&self.copies),
        }
    }
}

impl PartialEq for Counted {
    fn eq(&self, other: &Self) -> bool {
        (self.value, self.stamp) == (other.value, other.stamp)
    }
}

impl Stamped for Counted {
    fn stamp(&self) -> Stamp {
        self.stamp
    }
}

type Rows = PTree<u64, Counted, CountAndMaxStamp>;
type CountedGraph = Graph<u64, i64, Counted>;

fn node(
    compute: impl Fn(&mut Reads<'_, u64, i64, Counted>) -> Result<i64, Pending> + Send + Sync + 'static,
) -> FreshNode<u64, i64, Counted> {
    FreshNode::new(compute)
}

/// The store side: a 5,000-row tree it edits in place, and the row-copy
/// counter every row shares.
struct Store {
    rows: Rows,
    copies: Arc<AtomicU64>,
    source: SourceId,
}

impl Store {
    fn row(&self, value: i64, seq: u64) -> Counted {
        Counted {
            value,
            stamp: stamp(seq),
            copies: Arc::clone(&self.copies),
        }
    }

    /// Writes `writes` into the store's tree at `seq`, then hands the graph
    /// the new snapshot. The store's own edit is not counted.
    fn stage(&mut self, batch: &mut Batch<u64, i64, Counted>, seq: u64, writes: &[(u64, i64)]) {
        let edits = writes
            .iter()
            .map(|&(key, value)| Edit::Put(key, self.row(value, seq)));
        self.rows = self
            .rows
            .edit_batch(edits.collect::<Vec<_>>())
            .expect("edit rows");
        let changes = writes.iter().map(|&(key, _)| RowChange::Written {
            key,
            aspects: AspectMask::ALL,
        });
        batch.rows(self.source, self.rows.clone(), changes);
    }

    fn copies(&self) -> u64 {
        self.copies.load(Ordering::Relaxed)
    }
}

/// Exact readers of 40 keys, 10 band scans covering every row, a sum over
/// the bands and a lazy reader of key 7; settled at commit 1.
fn graph(cache: Option<TierTwoCache<u64, i64, Counted>>) -> (CountedGraph, Store, NodeId, NodeId) {
    let mut graph = cache.map_or_else(Graph::new, Graph::with_cache);
    let rows = PTree::new(HeapNodeStore::new());
    let source = graph.add_source(rows.clone()).expect("source");
    let mut store = Store {
        rows,
        copies: Arc::new(AtomicU64::new(0)),
        source,
    };
    for key in 0..READERS {
        let reader = node(move |reads| {
            Ok(reads
                .row(source, &(key * 97), AspectMask::ALL)?
                .map_or(0, |row| row.value))
        });
        graph
            .add(reader.memoized(RecipeId::new(key)))
            .expect("reader");
    }
    let width = ROWS / BANDS;
    let bands: Vec<NodeId> = (0..BANDS)
        .map(|band| {
            let scan = node(move |reads| {
                let mut sum = 0;
                reads.scan(
                    source,
                    &(band * width)..=&((band + 1) * width - 1),
                    |_, row| {
                        sum += row.value;
                    },
                )?;
                Ok(sum)
            });
            graph.add(scan).expect("band")
        })
        .collect();
    let total = graph
        .add(node(move |reads| {
            let mut sum = 0;
            for band in &bands {
                sum += *reads.get(*band)?;
            }
            Ok(sum)
        }))
        .expect("total");
    let lazy = graph
        .add(
            node(move |reads| {
                Ok(reads
                    .row(source, &7, AspectMask::ALL)?
                    .map_or(0, |row| row.value))
            })
            .lazy(),
        )
        .expect("lazy");
    let mut batch = Batch::new();
    let writes: Vec<(u64, i64)> = (0..ROWS).map(|key| (key, 1)).collect();
    store.stage(&mut batch, 1, &writes);
    graph.commit(stamp(1), batch).expect("commit");
    graph
        .settle_eager(&work(ExecutionRequestPolicy::Serial))
        .expect("settle");
    (graph, store, total, lazy)
}

#[test]
fn commit_and_settle_copy_no_row_under_every_policy() {
    for policy in policies() {
        let (mut graph, mut store, total, lazy) = graph(None);
        for seq in 2..12 {
            let key = (seq * 97) % ROWS;
            let mut batch = Batch::new();
            store.stage(&mut batch, seq, &[(key, seq as i64), (ROWS + seq, 1)]);
            let before = store.copies();
            graph.commit(stamp(seq), batch).expect("commit");
            let report = graph.settle_eager(&work(policy)).expect("settle");
            assert!(report.evaluated() >= 2);
            assert_eq!(graph.get(lazy, &work(policy)).expect("get"), Some(&1));
            assert_eq!(
                store.copies(),
                before,
                "{policy:?} copied a row at commit {seq}"
            );
        }
        let expected: i64 = 4_990 + (2..12).sum::<i64>();
        assert_eq!(graph.peek(total).expect("peek"), Some(&expected));
    }
}

#[test]
fn forked_branches_share_one_row_tree_and_copy_no_row() {
    let (graph, mut store, total, _) = graph(None);
    let base = store.rows.clone();
    let mut forks: Vec<CountedGraph> = (0..8).map(|_| graph.clone()).collect();
    for (at, fork) in forks.iter_mut().enumerate() {
        store.rows = base.clone();
        let mut batch = Batch::new();
        store.stage(&mut batch, 2, &[(at as u64 * 600, 10)]);
        let copied = store.copies();
        fork.commit(stamp(2), batch).expect("commit");
        fork.settle_eager(&work(ExecutionRequestPolicy::Serial))
            .expect("settle");
        assert_eq!(store.copies(), copied);
        assert_eq!(fork.peek(total).expect("peek"), Some(&(5_000 + 9)));
    }
    assert_eq!(graph.peek(total).expect("peek"), Some(&5_000));
}

#[test]
fn memoized_evaluations_copy_only_the_rows_they_read() {
    let cache = TierTwoCache::new(NonZeroUsize::new(4).expect("nonzero"));
    let (mut graph, mut store, _, _) = graph(Some(cache));
    let mut batch = Batch::new();
    store.stage(&mut batch, 2, &[(97, 5), (98, 5), (99, 5)]);
    let before = store.copies();
    graph.commit(stamp(2), batch).expect("commit");
    let report = graph
        .settle_eager(&work(ExecutionRequestPolicy::Serial))
        .expect("settle");
    assert_eq!(report.evaluated(), 3);
    assert_eq!(store.copies() - before, 1);
}
