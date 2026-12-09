//! A row snapshot whose pages fail to load refuses the call as
//! [`Error::SourceRead`], fail-closed: never read as an absent row, never
//! parked as a retry, and the graph keeps no output, read, mark or
//! obligation derived from the part it could read. The store here fails
//! either the one load at an armed index or every load from it on; each
//! court fails it both ways at every load the call makes, under every
//! policy, then checks the graph is exactly as before and settles as the
//! unfaulted run did once the store recovers.

use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::sync::{Arc, Mutex, PoisonError};

use worth_exec::ExecutionRequestPolicy;
use worth_ptree::{CountAndMaxStamp, Edit, Node, NodeStore, PTree};
use worth_signal::{
    AspectMask, AsyncNode, AsyncPolicy, Batch, Error, FreshNode, Graph, NodeId, Pending, Reads,
    RecipeId, RowChange, SourceId, TierTwoCache,
};

use crate::{policies, stamp, work, Cell};

/// The store refused a load.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct Injected;

impl std::fmt::Display for Injected {
    fn fmt(&self, formatter: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        formatter.write_str("injected load fault")
    }
}

type Page = Arc<Node<u64, Cell, CountAndMaxStamp, usize>>;

/// A paged store shared by its clones: flushed nodes live behind page
/// numbers, and the load after an armed allowance fails, alone or with
/// every later one.
#[derive(Clone, Default)]
pub struct Faulty {
    pages: Arc<Mutex<Vec<Page>>>,
    loads: Arc<AtomicU64>,
    /// Loads still allowed; `u64::MAX` when unarmed.
    allowed: Arc<AtomicU64>,
    /// Whether the store heals after one failed load.
    once: Arc<AtomicBool>,
}

impl Faulty {
    pub fn new() -> Self {
        let store = Self::default();
        store.heal();
        store
    }

    pub fn loads(&self) -> u64 {
        self.loads.load(Ordering::SeqCst)
    }

    /// Lets `loads` more loads succeed, then fails the next one, and with
    /// `every_later` every load after it too.
    pub fn fail_after(&self, loads: u64, every_later: bool) {
        self.once.store(!every_later, Ordering::SeqCst);
        self.allowed.store(loads, Ordering::SeqCst);
    }

    pub fn heal(&self) {
        self.allowed.store(u64::MAX, Ordering::SeqCst);
    }
}

impl NodeStore<u64, Cell, CountAndMaxStamp> for Faulty {
    type Handle = usize;
    type Error = Injected;

    fn load(&self, handle: &usize) -> Result<Page, Injected> {
        let spend = |left: u64| match left {
            0 => None,
            u64::MAX => Some(u64::MAX),
            left => Some(left - 1),
        };
        if self
            .allowed
            .try_update(Ordering::SeqCst, Ordering::SeqCst, spend)
            .is_err()
        {
            if self.once.load(Ordering::SeqCst) {
                self.heal();
            }
            return Err(Injected);
        }
        self.loads.fetch_add(1, Ordering::SeqCst);
        let pages = self.pages.lock().unwrap_or_else(PoisonError::into_inner);
        Ok(Arc::clone(&pages[*handle]))
    }

    fn persist(&self, node: &Node<u64, Cell, CountAndMaxStamp, usize>) -> Result<usize, Injected> {
        let mut pages = self.pages.lock().unwrap_or_else(PoisonError::into_inner);
        pages.push(Arc::new(node.clone()));
        Ok(pages.len() - 1)
    }
}

pub type Rows = PTree<u64, Cell, CountAndMaxStamp, Faulty>;
pub type FaultyGraph = Graph<u64, i64, Cell, Faulty>;
pub type FaultyReads<'g> = Reads<'g, u64, i64, Cell, Faulty>;

const ROWS: u64 = 2_000;
const BAND: u64 = 250;

/// `rows` flushed and reopened cold, so every read goes through `load`.
pub fn cold(rows: &Rows) -> Rows {
    let flushed = rows.flush().expect("flush");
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

pub fn fresh(
    compute: impl Fn(&mut FaultyReads<'_>) -> Result<i64, Pending> + Send + Sync + 'static,
) -> FreshNode<u64, i64, Cell, Faulty> {
    FreshNode::new(compute)
}

pub fn value(reads: &mut FaultyReads<'_>, source: SourceId, key: u64) -> Result<i64, Pending> {
    Ok(reads
        .row(source, &key, AspectMask::ALL)?
        .map_or(-1, |row| row.value))
}

/// Exact and memoized readers, band scans, a sum over them, an async node
/// whose request is a row, and a lazy pair of lazy row and band readers.
struct World {
    graph: FaultyGraph,
    store: Faulty,
    rows: Rows,
    source: SourceId,
    nodes: Vec<NodeId>,
    lazy: Vec<NodeId>,
    seq: u64,
}

impl World {
    fn new() -> Self {
        let cache = TierTwoCache::new(std::num::NonZeroUsize::new(4).expect("nonzero"));
        let mut graph = FaultyGraph::with_cache(cache);
        let store = Faulty::new();
        let rows = PTree::new(store.clone());
        let source = graph.add_source(rows.clone()).expect("source");
        // The async node applies first, so a later failed load must undo
        // the request it took.
        let fetch = AsyncNode::new(AsyncPolicy::once(), move |reads: &mut FaultyReads<'_>| {
            value(reads, source, 3)
        });
        let mut nodes = vec![graph.add(fetch).expect("fetch")];
        for key in (0..ROWS).step_by(150) {
            let exact = fresh(move |reads| value(reads, source, key));
            nodes.push(graph.add(exact).expect("exact"));
            let memo = fresh(move |reads| Ok(value(reads, source, key + 1)? * 2));
            nodes.push(
                graph
                    .add(memo.memoized(RecipeId::new(key)))
                    .expect("memoized"),
            );
        }
        let bands: Vec<NodeId> = (0..ROWS / BAND)
            .map(|band| {
                graph
                    .add(fresh(move |reads| scan(reads, source, band)))
                    .expect("band")
            })
            .collect();
        nodes.extend(&bands);
        let readers = nodes.clone();
        nodes.push(
            graph
                .add(fresh(move |reads| {
                    let mut sum = 0;
                    for node in &readers {
                        sum += *reads.get(*node)?;
                    }
                    Ok(sum)
                }))
                .expect("total"),
        );
        let row = graph
            .add(fresh(move |reads| value(reads, source, 1_234)).lazy())
            .expect("lazy row");
        let band = graph
            .add(fresh(move |reads| scan(reads, source, 5)).lazy())
            .expect("lazy band");
        // Pulling the pair settles its row reader before its band reader
        // loads, so a failed band load must undo the settled row reader.
        let pair = fresh(move |reads| Ok(*reads.get(row)? + *reads.get(band)?)).lazy();
        let lazy = vec![graph.add(pair).expect("lazy pair"), row, band];
        let mut world = Self {
            graph,
            store,
            rows,
            source,
            nodes,
            lazy,
            seq: 0,
        };
        let writes: Vec<(u64, i64)> = (0..ROWS).map(|key| (key, key as i64 % 7)).collect();
        let batch = world.stage(&writes);
        world.graph.commit(stamp(world.seq), batch).expect("commit");
        world
            .graph
            .settle_eager(&work(ExecutionRequestPolicy::Serial))
            .expect("settle");
        let pair = world.lazy[0];
        world
            .graph
            .get(pair, &work(ExecutionRequestPolicy::Serial))
            .expect("get");
        world
    }

    /// The next commit's batch writing `writes`, its snapshot reopened cold.
    fn stage(&mut self, writes: &[(u64, i64)]) -> Batch<u64, i64, Cell, Faulty> {
        self.seq += 1;
        let at = stamp(self.seq);
        let edits = writes
            .iter()
            .map(|&(key, value)| Edit::Put(key, Cell { value, stamp: at }));
        self.rows = cold(
            &self
                .rows
                .edit_batch(edits.collect::<Vec<_>>())
                .expect("edit"),
        );
        snapshot(self.source, &self.rows, writes)
    }

    /// Writes touching exact, memoized and async readers and two bands.
    fn edit(&mut self) {
        let batch = self.stage(&[(0, 40), (151, 41), (3, 42), (1_234, 43), (1_300, 44)]);
        self.graph.commit(stamp(self.seq), batch).expect("commit");
    }

    /// Everything a caller can observe of `graph`'s nodes.
    fn observed(&self, graph: &FaultyGraph) -> Vec<String> {
        let mut seen = vec![format!("{:?} {:?}", graph.revision(), graph.next_wake())];
        for node in self.nodes.iter().chain(&self.lazy) {
            seen.push(format!(
                "{:?} {:?} {:?} {:?}",
                graph.peek(*node),
                graph.is_current(*node),
                graph.explain(*node),
                graph.serving(*node),
            ));
        }
        seen.push(format!("{:?}", graph.cache().map(TierTwoCache::len)));
        seen.push(format!("{:?}", graph.export_obligations()));
        seen
    }

    /// Fails `call` at every load an unfaulted run of it on a fork makes,
    /// requiring each refusal to leave the graph exactly as it was, then
    /// runs it unfaulted and requires the oracle's outcome.
    fn refuse_at_every_load<T: std::fmt::Debug + PartialEq>(
        &mut self,
        mut call: impl FnMut(&mut FaultyGraph) -> Result<T, Error<Injected>>,
    ) -> u64 {
        let mut oracle = self.graph.clone();
        let loads = self.store.loads();
        let expected = call(&mut oracle).expect("unfaulted call");
        let needed = self.store.loads() - loads;
        let before = self.observed(&self.graph);
        for (allowed, every_later) in (0..needed).flat_map(|at| [(at, false), (at, true)]) {
            self.store.fail_after(allowed, every_later);
            let result = call(&mut self.graph);
            self.store.heal();
            let fault = format!("load {allowed} of {needed}, every later: {every_later}");
            assert!(
                matches!(result, Err(Error::SourceRead(Injected))),
                "{fault}: {result:?}"
            );
            assert_eq!(self.observed(&self.graph), before, "{fault}");
        }
        assert_eq!(
            call(&mut self.graph).expect("call after recovery"),
            expected
        );
        assert_eq!(self.observed(&self.graph), self.observed(&oracle));
        needed
    }
}

/// A batch handing over `rows` for `source` with `writes` changed.
fn snapshot(source: SourceId, rows: &Rows, writes: &[(u64, i64)]) -> Batch<u64, i64, Cell, Faulty> {
    let changes = writes.iter().map(|&(key, _)| RowChange::Written {
        key,
        aspects: AspectMask::ALL,
    });
    let mut batch = Batch::new();
    batch.rows(source, rows.clone(), changes);
    batch
}

fn scan(reads: &mut FaultyReads<'_>, source: SourceId, band: u64) -> Result<i64, Pending> {
    let mut sum = 0;
    reads.scan(
        source,
        &(band * BAND)..=&((band + 1) * BAND - 1),
        |_, row| sum += row.value,
    )?;
    Ok(sum)
}

/// What a settlement reports, minus its timing-free counters' order.
fn settled(report: worth_signal::SettleReport<i64>) -> (u64, u64, u64, Vec<NodeId>, String) {
    (
        report.evaluated(),
        report.memo_hits(),
        report.range_checks(),
        report.changed().to_vec(),
        format!("{:?}", report.commands()),
    )
}

#[test]
fn settle_eager_refused_at_every_load_keeps_the_graph_under_every_policy() {
    for policy in policies() {
        let mut world = World::new();
        world.edit();
        let mut range_checks = 0;
        let needed = world.refuse_at_every_load(|graph| {
            let report = graph.settle_eager(&work(policy))?;
            range_checks = report.range_checks();
            Ok(settled(report))
        });
        assert!(needed >= 20, "{policy:?} settles with {needed} loads");
        assert!(
            range_checks > 0,
            "range summaries are among the failed loads"
        );
    }
}

#[test]
fn get_refused_at_every_load_keeps_the_graph_and_settles_after() {
    for policy in policies() {
        let mut world = World::new();
        world.edit();
        let pair = world.lazy[0];
        let needed =
            world.refuse_at_every_load(|graph| Ok(graph.get(pair, &work(policy))?.copied()));
        assert!(needed >= 4, "{policy:?} pulls with {needed} loads");
    }
}

#[test]
fn commit_refused_at_every_load_changes_nothing() {
    let mut world = World::new();
    let writes = [(7, 70), (1_999, 71), (2_500, 72)];
    world.stage(&writes);
    let at = stamp(world.seq);
    let (source, rows) = (world.source, world.rows.clone());
    let needed = world.refuse_at_every_load(move |graph| {
        let invalidation = graph.commit(at, snapshot(source, &rows, &writes))?;
        Ok(invalidation.entered().to_vec())
    });
    assert!(needed >= 2, "the commit stages with {needed} loads");
}
