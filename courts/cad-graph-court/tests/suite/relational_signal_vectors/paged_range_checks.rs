//! The model's range vector replayed through a signal graph whose range
//! checks read a paged tree flushed to, and read back cold from, a
//! `worth-store` store.

use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::Arc;

use worth_exec::{CancellationToken, ExecutionBudget, ExecutionRequestPolicy, Work};
use worth_id::{CommitSeq, RecoveryEpoch, Stamp};
use worth_ptree::{CountAndMaxStamp, Edit, PTree, Stamped};
use worth_relational::{Error, Incoming, Outgoing, PageCodec, PagedTreeStore};
use worth_signal::{AspectMask, Batch, FreshNode, Graph, RowChange};
use worth_store::{RamDisk, RamMedia, Store, StoreConfig};

use super::vector;

/// A row of the paged tree: only the stamp of the commit that wrote it.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
struct Row(Stamp);

impl Stamped for Row {
    fn stamp(&self) -> Stamp {
        self.0
    }
}

impl PageCodec for Row {
    type Wire = u64;

    fn wire(&self, _: &mut Outgoing<'_>) -> Result<u64, Error> {
        Ok(self.0.seq().get())
    }

    fn unwire(seq: u64, _: &mut Incoming<'_>) -> Result<Self, Error> {
        Ok(Self(stamp(seq)))
    }
}

fn stamp(seq: u64) -> Stamp {
    Stamp::new(RecoveryEpoch::FIRST, CommitSeq::new(seq))
}

type Paged = PagedTreeStore<u64, Row, CountAndMaxStamp>;
type PagedRows = PTree<u64, Row, CountAndMaxStamp, Paged>;

fn serial() -> Work {
    Work::new(
        ExecutionRequestPolicy::Serial,
        ExecutionBudget::new(None, None),
        CancellationToken::never(),
    )
}

/// `rows` with `edits` applied at `seq`, flushed to store pages and read
/// back cold, so every later read loads and decodes real pages.
fn committed(rows: &PagedRows, seq: u64, writes: &[u64], removes: &[u64]) -> PagedRows {
    let edits = removes
        .iter()
        .map(|key| Edit::Remove(*key))
        .chain(writes.iter().map(|key| Edit::Put(*key, Row(stamp(seq)))));
    let flushed = rows.edit_batch(edits).unwrap().flush().unwrap();
    match flushed.root_handle() {
        Some(root) => PTree::from_cold_root(
            rows.store().clone(),
            *root,
            flushed.len(),
            flushed.summary(),
        ),
        None => flushed,
    }
}

#[test]
fn range_vector_replays_through_a_signal_graph_over_store_pages() {
    let cases = vector("rangeVector");
    assert_eq!(
        cases.len(),
        9,
        "the model's range cases were not all parsed"
    );
    for case in cases {
        let [absent, written, removed, lo, n, moved] = &case[..] else {
            panic!("a range case has six fields: {case:?}");
        };
        let (absent, written) = (absent.numbers(), written.numbers());
        // The model's commit writes over a removal of the same key.
        let removed: Vec<u64> = removed
            .numbers()
            .into_iter()
            .filter(|key| !written.contains(key))
            .collect();
        let (lo, high) = (lo.number(), lo.number() + n.number() - 1);
        let (store, _) = Store::open(
            RamMedia::new(&RamDisk::new()),
            StoreConfig::new(cad_graph_court::HOME),
        )
        .unwrap();
        let empty = PTree::new(Paged::new(store.pages().clone()));
        let mut graph = Graph::<u64, u64, Row, Paged>::new();
        let source = graph.add_source(empty.clone()).unwrap();
        let evaluations = Arc::new(AtomicU64::new(0));
        let counter = Arc::clone(&evaluations);
        graph
            .add(FreshNode::new(move |reads| {
                counter.fetch_add(1, Ordering::Relaxed);
                reads.scan(source, &lo..=&high, |_, _| {})
            }))
            .unwrap();

        let present: Vec<u64> = (0..20).filter(|key| !absent.contains(key)).collect();
        let before = committed(&empty, 1, &present, &[]);
        let mut batch = Batch::new();
        batch.rows(
            source,
            before.clone(),
            present.iter().map(|key| RowChange::Written {
                key: *key,
                aspects: AspectMask::ALL,
            }),
        );
        graph.commit(stamp(1), batch).unwrap();
        graph.settle_eager(&serial()).unwrap();

        let after = committed(&before, 2, &written, &removed);
        let changes = written
            .iter()
            .map(|key| RowChange::Written {
                key: *key,
                aspects: AspectMask::ALL,
            })
            .chain(removed.iter().map(|key| RowChange::Removed { key: *key }));
        let mut batch = Batch::new();
        batch.rows(source, after.clone(), changes);
        graph.commit(stamp(2), batch).unwrap();
        let settled_once = evaluations.load(Ordering::Relaxed);
        graph.settle_eager(&serial()).unwrap();
        let rescanned = evaluations.load(Ordering::Relaxed) > settled_once;

        let summary = |rows: &PagedRows| rows.range_summary(&lo..=&high).unwrap();
        assert_eq!(
            summary(&after) != summary(&before),
            moved.flag(),
            "summary verdict for {case:?}"
        );
        assert_eq!(rescanned, moved.flag(), "rescan verdict for {case:?}");
    }
}
