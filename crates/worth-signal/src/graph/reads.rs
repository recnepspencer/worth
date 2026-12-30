//! What a derived node's computation reads through: every read answers from
//! the graph's current state and records the dependency it creates.
//!
//! Produced rows are dependencies on the nodes that supply them.

mod region;
mod replay;
pub use replay::ReadsClear;

use std::ops::{Deref, RangeInclusive};

use worth_exec::Work;
use worth_id::Stamp;
use worth_ptree::{CountAndMaxStamp, HeapNodeStore, NodeStore, PTree, RegionLaw, Summary};

use super::recorded::{Recorded, Recording};
use super::wave::Lend;
use crate::graph::bounds::{GraphKey, GraphRow, GraphStore, GraphValue};
use crate::graph::dependency::{Dep, RangeKeys};
use crate::graph::node::NodeId;
use crate::graph::obligation::Serving;
use crate::graph::regions::NoRegions;
use crate::graph::source::{Producer, SourceId, SourceState};
use crate::graph::Graph;
use crate::{Error, StoreFault};
use std::sync::Arc;

/// Why a read could not answer now. Return it with `?`: the graph settles
/// what the read waited for and evaluates the node again, or records that
/// the node has no output yet, or refuses the settlement if a row could not
/// be read.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct Pending(pub(crate) Wait);

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub(crate) enum Wait {
    /// The node read is not up to date yet.
    Blocked(usize),
    /// The node read has no output.
    Unavailable,
    UnknownNode(NodeId),
    UnknownSource(SourceId),
    /// A row snapshot could not be read; the reads keep the store's error.
    SourceRead,
}

/// The reads of one evaluation.
pub struct Reads<'g, K, V, R = Stamp, N = HeapNodeStore, G: RegionLaw = NoRegions>
where
    N: NodeStore<K, R, CountAndMaxStamp>,
{
    graph: &'g Graph<K, V, R, N, G>,
    reader: NodeId,
    external: bool,
    pub(super) inherited_hold: bool,
    deps: Recording<'g, K, G>,
    lend: Option<&'g Lend<'g, K, R>>,
    /// The piece of work the evaluation runs under.
    work: &'g Work,
    /// The first row read that failed or charge that was refused. Once set,
    /// every row read fails and the evaluation is refused whatever the
    /// computation returns.
    failure: Option<StoreFault<N::Error>>,
}

impl<'g, K: GraphKey, V: GraphValue, R: GraphRow, N: GraphStore<K, R>, G: RegionLaw>
    Reads<'g, K, V, R, N, G>
{
    pub(super) fn new(
        (graph, reader): (&'g Graph<K, V, R, N, G>, NodeId),
        previous: &'g Recorded<K, G>,
        external: bool,
        lend: Option<&'g Lend<'g, K, R>>,
        work: &'g Work,
    ) -> Self {
        let deps = Recording::new(previous);
        Self {
            graph,
            reader,
            external,
            inherited_hold: false,
            lend,
            work,
            deps,
            failure: None,
        }
    }

    pub(super) fn retain_suffix(self, previous: &Recorded<K, G>) -> Recorded<K, G> {
        self.deps.retain_suffix(previous)
    }

    /// The recorded reads, or the store error or stop that refuses them.
    pub(super) fn finish(self) -> Result<Recorded<K, G>, StoreFault<N::Error>> {
        match self.failure {
            Some(error) => Err(error),
            None => Ok(self.deps.finish()),
        }
    }

    /// The settlement's own work, on the piece evaluating this node. Follow
    /// it with [`settle_work`](Self::settle_work) before trusting an answer
    /// computed under it.
    pub fn work(&self) -> &'g Work {
        self.work
    }

    /// Refuses with the first stop of [`work`](Self::work) and keeps it,
    /// even where the computation handled it.
    pub fn settle_work(&mut self) -> Result<(), worth_exec::Error> {
        self.work
            .require_running()
            .inspect_err(|stop| self.stop(*stop))
    }

    /// Ends the settlement with `stop`, whatever the computation returns:
    /// the node keeps the output it had. The first failure stays.
    pub fn stop(&mut self, stop: worth_exec::Error) {
        self.failure
            .get_or_insert(StoreFault::Domain(Error::Work(stop)));
    }

    /// Keep the cost of this callback separate from the graph's own work.
    pub fn record_cost<T>(
        &mut self,
        run: impl FnOnce(&mut Self) -> T,
    ) -> (T, Option<worth_exec::CostRecord>) {
        self.work.record_cost(|| run(self))
    }

    /// The exact current output of `node`: any change to it re-evaluates
    /// the reader. An async node's output is its result while it may be
    /// served, fresh or stale.
    pub fn get(&mut self, node: NodeId) -> Result<&'g V, Pending> {
        self.observe(node)?;
        self.displayed(node)
    }

    /// What `node` serves now, which for an async node tells a loading or
    /// failed result from a ready or stale one. Reading an async node makes
    /// the reader wait on it: the graph asks the host to run it.
    pub fn serving(&mut self, node: NodeId) -> Result<Serving<'g, V>, Pending> {
        self.observe(node)?;
        Ok(self.graph.served(node.index()))
    }

    fn displayed(&mut self, node: NodeId) -> Result<&'g V, Pending> {
        let (value, held) = self
            .graph
            .displayed(node.index())
            .ok_or(Pending(Wait::Unavailable))?;
        if held && self.external {
            return Err(Pending(Wait::Unavailable));
        }
        self.inherited_hold |= held;
        Ok(value)
    }

    fn observe(&mut self, node: NodeId) -> Result<(), Pending> {
        self.graph
            .check(node)
            .map_err(|_| Pending(Wait::UnknownNode(node)))?;
        self.observe_index(node.index(), false).map(drop)
    }

    fn observe_index(&mut self, index: usize, observed: bool) -> Result<Stamp, Pending> {
        let graph = self.graph;
        if graph.branch.marks[index] {
            return Err(Pending(Wait::Blocked(index)));
        }
        let seen = graph.change_stamp(index, observed);
        self.deps.push(Dep::Node {
            node: index,
            seen,
            observed,
        });
        Ok(seen)
    }

    /// Borrows the producing node's value before projection into a row.
    /// Use only the projection declared by [`Signal::observed_by`](crate::Signal::observed_by).
    /// The caller must know that this key is produced. An unbound key
    /// has no node dependency and is not a read of the source row.
    pub fn producer_value(&mut self, source: SourceId, key: &K) -> Result<Option<&'g V>, Pending> {
        match self.source(source)?.producer_of(key) {
            Some((node, _)) => {
                self.observe_index(node, self.graph.observes_projection(node))?;
                self.displayed(self.graph.id(node)).map(Some)
            }
            None => {
                if let Some(missing) = &self.graph.branch.scratch.unbound {
                    missing
                        .lock()
                        .unwrap_or_else(std::sync::PoisonError::into_inner)
                        .insert((key.clone(), self.reader));
                }
                Ok(None)
            }
        }
    }

    /// The row at `key`, if any, lent in place: the whole entry holding
    /// it, as the source's [`SourceLayout`](crate::SourceLayout) says, for
    /// the reader to take its part from. The read depends on `key` alone:
    /// writes to other keys of the same entry do not re-evaluate it.
    ///
    /// A key a node [produces](crate::Signal::produces) is read from
    /// that node instead: the read waits while the producer is dirty and
    /// re-evaluates the reader whenever its projected output changes.
    pub fn row(
        &mut self,
        source: SourceId,
        key: &K,
    ) -> Result<Option<impl Deref<Target = R> + use<'g, K, V, R, N, G>>, Pending> {
        let state = self.source(source)?;
        let (at, id) = (self.deps.len(), source.index());
        if let Some((stamp, row)) = self.lend.and_then(|lend| lend(at, source, key, None)) {
            self.deps.point(id, key, Some(stamp));
            return Ok(Some(RowRef::Shared(row)));
        }
        if let Some(producer) = state.producer_of(key) {
            return Ok(self.produced(producer)?.map(RowRef::Produced));
        }
        let physical = state.layout.entry(key);
        if let Some((stamp, row)) = self
            .lend
            .and_then(|lend| lend(at, source, key, Some(&physical)))
        {
            self.deps.point(id, key, Some(stamp));
            return Ok(Some(RowRef::Shared(row)));
        }
        let entry = state
            .rows
            .get(&physical)
            .map_err(|error| self.fail(error))?;
        let seen = entry.as_ref().and_then(|row| state.layout.part(row, key));
        self.deps.point(id, key, seen);
        Ok(entry.filter(|_| seen.is_some()).map(RowRef::Stored))
    }

    /// The row `producer` makes now, read as a dependency on it; blocked
    /// while it is dirty, so a stale row is never read.
    fn produced(&mut self, producer: Producer) -> Result<Option<R>, Pending> {
        let seen = self.observe_index(producer.0, self.graph.observes_projection(producer.0))?;
        Ok(self.graph.produced_row(producer, seen))
    }

    /// Calls `each` for every row in `range`, in key order, recording one
    /// range dependency however many rows it holds. Returns the row count.
    /// A produced key in the range yields its producer's row in place of
    /// the snapshot's, and its producer is read as by [`Reads::row`].
    pub fn scan(
        &mut self,
        source: SourceId,
        range: RangeInclusive<&K>,
        each: impl FnMut(&K, &R),
    ) -> Result<u64, Pending> {
        self.scan_of(source, range, None, each)
    }

    /// [`Reads::scan`] of one part of every entry in `range`, the part
    /// `part` names in its own entry under the source's
    /// [`SourceLayout`](crate::SourceLayout): only the produced keys alike
    /// `part` yield their producers' rows, and only their producers are
    /// read, so a rollup over one field never waits on the producers of
    /// another, its own output included. Every snapshot entry in the range
    /// is still yielded, holding other parts as the last commit left them;
    /// the reader takes only `part`'s rows from it, and an entry the
    /// layout's `part` answers `None` for holds nothing of `part`. Under
    /// [`SourceLayout::whole`](crate::SourceLayout::whole) every key is
    /// alike, so this scans as [`Reads::scan`] does.
    pub fn scan_part(
        &mut self,
        source: SourceId,
        range: RangeInclusive<&K>,
        part: &K,
        each: impl FnMut(&K, &R),
    ) -> Result<u64, Pending> {
        self.scan_of(source, range, Some(part), each)
    }

    fn scan_of(
        &mut self,
        source: SourceId,
        range: RangeInclusive<&K>,
        part: Option<&K>,
        mut each: impl FnMut(&K, &R),
    ) -> Result<u64, Pending> {
        let state = self.source(source)?;
        let (low, high) = range.into_inner();
        let produced = self.produced_in(state, (low, high), part)?;
        let (seen, count) = merge_rows(&state.rows, (low, high), &produced, &mut each)
            .map_err(|error| self.fail(error))?;
        self.record_range(source, low, high, part, seen);
        Ok(count)
    }

    /// Stop visiting an authored range at the first decisive row. Track
    /// the entire predicate, including a miss. A produced key requires
    /// the ordinary overlay scan and cannot be silently read as authored.
    pub fn scan_authored_while(
        &mut self,
        source: SourceId,
        range: RangeInclusive<&K>,
        mut each: impl FnMut(&mut Self, &K, &R) -> Result<bool, Pending>,
    ) -> Result<(), Pending> {
        let state = self.source(source)?;
        let (low, high) = range.into_inner();
        if !self.produced_in(state, (low, high), None)?.is_empty() {
            return Err(Pending(Wait::Unavailable));
        }
        let seen = state
            .rows
            .range_summary(low..=high)
            .map_err(|e| self.fail(e))?;
        self.record_range(source, low, high, None, seen);
        let mut answer = Ok(true);
        state
            .rows
            .visit_while(low..=high, false, |key, row| {
                answer = each(self, key, row);
                answer == Ok(true)
            })
            .map_err(|e| self.fail(e))?;
        answer.map(|_| ())
    }

    fn record_range(
        &mut self,
        source: SourceId,
        low: &K,
        high: &K,
        part: Option<&K>,
        seen: CountAndMaxStamp,
    ) {
        let keys = match self.deps.previous() {
            Some(Dep::Range { keys, .. })
                if &keys.low == low && &keys.high == high && keys.part.as_ref() == part =>
            {
                keys.clone()
            }
            _ => Arc::new(RangeKeys {
                low: low.clone(),
                high: high.clone(),
                part: part.cloned(),
            }),
        };
        self.deps.push(Dep::Range {
            source: source.index(),
            keys,
            seen,
        });
    }

    /// The produced rows in `low..=high` alike `part` if one is named, in
    /// key order, each producer read as a dependency; none, allocating
    /// nothing, where no key is produced.
    fn produced_in(
        &mut self,
        state: &SourceState<K, R, N, G>,
        (low, high): (&K, &K),
        part: Option<&K>,
    ) -> Result<Vec<(K, Option<R>)>, Pending> {
        let mut producers = Vec::new();
        if state.produced.is_empty() || low > high {
            return Ok(Vec::new());
        }
        let Ok(_entered) = state.produced.visit(
            low..=high,
            |_| true,
            |key, producer| {
                if part.is_none_or(|part| state.layout.alike(part, key)) {
                    producers.push((key.clone(), *producer));
                }
            },
        );
        producers
            .into_iter()
            .map(|(key, producer)| Ok((key, self.produced(producer)?)))
            .collect()
    }

    fn source(&self, source: SourceId) -> Result<&'g SourceState<K, R, N, G>, Pending> {
        if self.failure.is_some() {
            return Err(Pending(Wait::SourceRead));
        }
        self.graph
            .branch
            .sources
            .get(source.index())
            .ok_or(Pending(Wait::UnknownSource(source)))
    }

    /// Keeps the first store error and refuses the read. A stop the work
    /// already met came before it.
    fn fail(&mut self, error: N::Error) -> Pending {
        if let Some(stop) = self.work.first_stop() {
            self.stop(stop);
        }
        self.failure.get_or_insert(StoreFault::Storage(error));
        Pending(Wait::SourceRead)
    }

    /// The revision the reads answer at. This observation is absent from
    /// recorded dependencies. A producer using it cannot transfer its result
    /// across snapshots via [Self::replay_exact].
    pub fn revision(&self) -> Stamp {
        self.graph.branch.revision
    }
}

/// Calls `each` for every snapshot row in `low..=high` merged in key order
/// with the `produced` rows, which shadow the snapshot's at their keys.
/// Returns the snapshot range's summary and the number of rows yielded.
fn merge_rows<K: GraphKey, R: GraphRow, N: GraphStore<K, R>>(
    rows: &PTree<K, R, CountAndMaxStamp, N>,
    (low, high): (&K, &K),
    produced: &[(K, Option<R>)],
    each: &mut dyn FnMut(&K, &R),
) -> Result<(CountAndMaxStamp, u64), N::Error> {
    let mut count = 0;
    // A single resident leaf can supply both rows and the proof. Use
    // the tree's own summary law, including multi-atom entries.
    if produced.is_empty()
        && let Some(entries) = rows.range_cursor().resident(&(low.clone()..=high.clone()))
    {
        let mut seen = CountAndMaxStamp::default();
        for (key, row) in entries {
            let entry = CountAndMaxStamp::entry(key, row);
            seen = <CountAndMaxStamp as Summary<K, R>>::combine(&seen, &entry);
            count += 1;
            each(key, row);
        }
        return Ok((seen, count));
    }
    let mut next = produced.iter().peekable();
    let mut emit = |key: &K, row: &R| {
        count += 1;
        each(key, row);
    };
    let seen = rows.range_summary(low..=high)?;
    rows.visit(
        low..=high,
        |_| true,
        |key, row| {
            let mut shadowed = false;
            while let Some((at, made)) = next.next_if(|(at, _)| at <= key) {
                if let Some(made) = made {
                    emit(at, made);
                }
                shadowed |= at == key;
            }
            if !shadowed {
                emit(key, row);
            }
        },
    )?;
    for (at, made) in next {
        if let Some(made) = made {
            emit(at, made);
        }
    }
    Ok((seen, count))
}

/// A row read: lent from the snapshot, or made by its producer.
enum RowRef<'a, B, R> {
    Shared(&'a R),
    Stored(B),
    Produced(R),
}

impl<B: Deref<Target = R>, R> Deref for RowRef<'_, B, R> {
    type Target = R;

    fn deref(&self) -> &R {
        match self {
            Self::Stored(row) => row,
            Self::Shared(row) => row,
            Self::Produced(row) => row,
        }
    }
}
