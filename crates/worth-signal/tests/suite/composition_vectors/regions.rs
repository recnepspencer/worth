//! The vectors of `RegionCrossing.lean` replayed through a graph whose host
//! keeps its own ordered index: what runs after each commit, what a proof
//! lets a graph adopt, and what a reopened graph is crossed by.

use std::collections::BTreeMap;

use worth_ptree::{CountAndMaxStamp, Crossing, Edit, HeapNodeStore, PTree, RegionLaw};
use worth_signal::{
    Batch, Graph, NodeId, OutsidePhase, Pending, Reads, RowChange, Signal, SourceId,
};

use super::{vector, Field};
use crate::{serial, stamp, Cell};

const MODEL: &str =
    include_str!("../../../../../proofs/lean/composition/relational_signal/RegionCrossing.lean");
/// The model's `width`: a row's position is its key times this, plus its ID.
const WIDTH: u64 = 16;

/// Positions `low..=high` of one owner, or of every owner for lane zero.
#[derive(Clone, Debug, Eq, PartialEq)]
struct Span {
    lane: u64,
    low: u64,
    high: u64,
    ordered: bool,
}

/// A lane and a position in it.
type At = (u64, u64);

#[derive(Clone, Debug, Eq, PartialEq)]
enum Spans {}

impl RegionLaw for Spans {
    type Place = At;
    type Region = Span;
    type Image = At;
    type Cover = (At, At);

    fn place(region: &Span) -> At {
        (region.lane, region.low)
    }

    fn cover(region: &Span) -> (At, At) {
        ((region.lane, region.lane), (region.low, region.high))
    }

    fn join(a: &(At, At), b: &(At, At)) -> (At, At) {
        let widest = |a: At, b: At| (a.0.min(b.0), a.1.max(b.1));
        (widest(a.0, b.0), widest(a.1, b.1))
    }

    fn may_enter((lane, at): &At, (lanes, span): &(At, At)) -> bool {
        (lanes.0..=lanes.1).contains(lane) && (span.0..=span.1).contains(at)
    }

    fn holds((lane, at): &At, region: &Span) -> bool {
        *lane == region.lane && (region.low..=region.high).contains(at)
    }

    fn crosses(before: Option<&At>, after: Option<&At>, region: &Span) -> bool {
        let held = |image: Option<&At>| image.copied().filter(|at| Self::holds(at, region));
        let (old, new) = (held(before), held(after));
        old.is_some() != new.is_some() || (region.ordered && old != new)
    }
}

type Tracked = Graph<u64, u64, Cell, HeapNodeStore, Spans>;

/// The rows with a key in `low..=high`, or only the first by key and ID.
#[derive(Clone)]
struct Query {
    lane: u64,
    low: u64,
    high: u64,
    first: bool,
}

impl Query {
    fn read(fields: &[Field]) -> Self {
        Self {
            lane: fields[0].number(),
            low: fields[1].number(),
            high: fields[2].number(),
            first: fields[3].flag(),
        }
    }
}

type Placed = BTreeMap<u64, (u64, u64)>;

/// The answer as a mask of row IDs, and the region it rests on.
fn answer(query: &Query, placed: &Placed) -> (u64, Span) {
    let mut found: Vec<_> = placed
        .iter()
        .filter(|(_, (owner, _))| query.lane == 0 || *owner == query.lane)
        .filter(|(_, (_, key))| (query.low..=query.high).contains(key))
        .map(|(row, (_, key))| (key * WIDTH + row, *row))
        .collect();
    found.sort_unstable();
    let mut high = query.high * WIDTH + (WIDTH - 1);
    if query.first {
        found.truncate(1);
        high = found.first().map_or(high, |(at, _)| *at);
    }
    let region = Span {
        lane: query.lane,
        low: query.low * WIDTH,
        high,
        ordered: query.first,
    };
    (found.iter().map(|(_, row)| 1 << row).sum(), region)
}

/// One outside commit's evidence, or none once it is lost.
type Evidence = (Vec<(SourceId, Crossing<Spans>)>, Vec<(SourceId, u64)>);

fn phases(told: &[Option<Evidence>]) -> Vec<Option<OutsidePhase<'_, u64, Spans>>> {
    fn phase((crossings, keys): &Evidence) -> OutsidePhase<'_, u64, Spans> {
        OutsidePhase { crossings, keys }
    }
    told.iter().map(|told| told.as_ref().map(phase)).collect()
}

#[derive(Clone)]
struct Host {
    graph: Tracked,
    source: SourceId,
    readers: BTreeMap<NodeId, Query>,
    placed: Placed,
    rows: PTree<u64, Cell, CountAndMaxStamp>,
    seq: u64,
}

impl Host {
    fn new(queries: &[Query]) -> Self {
        Self::over(queries, PTree::new(HeapNodeStore::new()), 1)
    }

    fn over(queries: &[Query], rows: PTree<u64, Cell, CountAndMaxStamp>, seq: u64) -> Self {
        let mut graph = Tracked::new();
        graph.commit(stamp(seq), Batch::new()).unwrap();
        let source = graph.add_source(rows.clone()).unwrap();
        let readers = queries.iter().map(|query| {
            let node = graph.add(Signal::derive(|_| Ok(0))).unwrap();
            (node, query.clone())
        });
        let readers = readers.collect();
        Self {
            graph,
            source,
            readers,
            placed: Placed::new(),
            rows,
            seq,
        }
    }

    /// Commits one row's new owner and key; owner zero removes it.
    fn put(&mut self, write: &[u64]) -> Evidence {
        let &[row, owner, key] = write else {
            panic!("a write names a row, an owner and a key");
        };
        self.seq += 1;
        let at = stamp(self.seq);
        let (old, edit, change) = if owner == 0 {
            let change = RowChange::Removed { key: row };
            (self.placed.remove(&row), Edit::Remove(row), change)
        } else {
            let cell = Cell {
                value: i64::try_from(key).unwrap(),
                stamp: at,
            };
            let change = RowChange::Written { key: row };
            let old = self.placed.insert(row, (owner, key));
            (old, Edit::Put(row, cell), change)
        };
        let new = self.placed.get(&row).copied();
        self.rows = self.rows.edit_batch([edit]).unwrap();
        // The owners the row left and entered, and the whole index.
        let mut lanes = vec![0];
        lanes.extend(old.iter().chain(&new).map(|(owner, _)| *owner));
        lanes.sort_unstable();
        lanes.dedup();
        let shown = |place: Option<(u64, u64)>, lane| {
            let (owner, key) = place?;
            (lane == 0 || owner == lane).then_some((lane, key * WIDTH + row))
        };
        let crossings: Vec<_> = lanes
            .into_iter()
            .map(|lane| Crossing {
                before: shown(old, lane),
                after: shown(new, lane),
            })
            .collect();
        let mut batch = Batch::new();
        batch.rows(self.source, self.rows.clone(), vec![change]);
        batch.crossings(self.source, crossings.clone());
        self.graph.commit(at, batch).unwrap();
        let crossings: Vec<_> = (crossings.into_iter())
            .map(|crossing| (self.source, crossing))
            .collect();
        (crossings, vec![(self.source, row)])
    }

    /// Reads one row before its region, so the region's place among the
    /// reads is not its place among the regions.
    fn compute(
        &self,
        node: NodeId,
        reads: &mut Reads<'_, u64, u64, Cell, HeapNodeStore, Spans>,
    ) -> Result<u64, Pending> {
        reads.row(self.source, &0)?;
        let (found, region) = answer(&self.readers[&node], &self.placed);
        reads.region(self.source, region)?;
        Ok(found)
    }

    /// Settles every reader: which ran, by number.
    fn settle(&mut self) -> Vec<u64> {
        let nodes: Vec<_> = self.readers.keys().copied().collect();
        let mut graph = self.graph.clone();
        let (_, ran) = graph
            .settle_wave(&nodes, &serial(), |node, reads| {
                self.compute(node, reads).map(|found| (found, ()))
            })
            .unwrap();
        self.graph = graph;
        let place = |node| nodes.iter().position(|at| *at == node).unwrap() as u64;
        ran.into_iter().map(|(node, ())| place(node)).collect()
    }

    fn answers(&self) -> Vec<u64> {
        let peek = |node: &NodeId| *self.graph.peek(*node).unwrap().unwrap();
        self.readers.keys().map(peek).collect()
    }

    /// A new graph over the same rows, holding what this one exported.
    fn reopened(&self) -> Self {
        let queries: Vec<_> = self.readers.values().cloned().collect();
        let mut next = Self::over(&queries, self.rows.clone(), self.seq);
        next.placed = self.placed.clone();
        next.graph
            .hydrate_settled(self.graph.export_settled())
            .unwrap();
        next
    }

    /// Offers the reader `value` under a proof made on `made`, or on this
    /// graph itself: whether it was taken.
    fn adopt(
        &mut self,
        made: Option<&Self>,
        value: u64,
        told: &[Option<Evidence>],
        from: &Self,
    ) -> bool {
        let node = *self.readers.keys().next().unwrap();
        let reads: Vec<_> = from.graph.recorded_reads(node).unwrap().collect();
        let prover = made.map_or(&self.graph, |made| &made.graph);
        let clear = prover.clear_reads(&reads, phases(told));
        let clock = self.graph.clock();
        let mut graph = std::mem::take(&mut self.graph);
        let (_, taken) = graph
            .settle_wave(&[node], &serial(), |node, reads| {
                if clear
                    .as_ref()
                    .is_some_and(|clear| reads.replay_exact(clock, clear))
                {
                    return Ok((value, true));
                }
                self.compute(node, reads).map(|found| (found, false))
            })
            .unwrap();
        self.graph = graph;
        taken[0].1
    }
}

fn queries() -> Vec<Query> {
    vector(MODEL, "readers")
        .iter()
        .map(|q| Query::read(q))
        .collect()
}

#[test]
fn settle_vector_replays_through_commits_and_reopened_graphs() {
    let queries = queries();
    assert_eq!(queries.len(), 5, "the model's readers were not all parsed");
    let mut host = Host::new(&queries);
    assert_eq!(host.settle(), [0, 1, 2, 3, 4]);
    let steps = vector(MODEL, "settleVector");
    assert_eq!(steps.len(), 16, "the model's steps were not all parsed");
    for (at, step) in steps.iter().enumerate() {
        let write: Vec<u64> = step[..3].iter().map(Field::number).collect();
        if write[0] == 0 {
            host = host.reopened();
        } else {
            host.put(&write);
        }
        assert_eq!(host.settle(), step[3].numbers(), "step {at}: {step:?}");
        assert_eq!(host.answers(), step[4].numbers(), "step {at}: {step:?}");
    }
}

/// The model's `based`, settled nowhere, and a fork that has computed.
fn proposed() -> (Host, Host) {
    let mut base = Host::new(&queries()[..1]);
    base.put(&[1, 2, 10]);
    let mut worker = base.clone();
    worker.settle();
    assert_eq!(worker.answers(), [0]);
    (base, worker)
}

/// Commits each write; a row of zero stands for lost evidence.
fn told(host: &mut Host, writes: &Field) -> Vec<Option<Evidence>> {
    let writes = writes.tuples().iter();
    writes.map(|w| (w[0] != 0).then(|| host.put(w))).collect()
}

#[test]
fn proposal_vector_replays_against_every_outside_phase() {
    let offers = vector(MODEL, "proposalVector");
    assert_eq!(offers.len(), 8, "the model's offers were not all parsed");
    for offer in offers {
        let (mut home, worker) = proposed();
        let outside = told(&mut home, &offer[0]);
        let taken = home.adopt(None, 0, &outside, &worker);
        assert_eq!(taken, offer[1].flag(), "{offer:?}");
        assert_eq!(home.answers(), [offer[3].number()], "{offer:?}");
    }
}

#[test]
fn twin_vector_replays_between_forks_at_one_stamp() {
    let twins = vector(MODEL, "twinVector");
    assert_eq!(twins.len(), 3, "the model's twins were not all parsed");
    for twin in twins {
        let (base, worker) = proposed();
        let (mut made, mut given) = (base.clone(), base);
        let outside = told(&mut made, &twin[0]);
        told(&mut given, &twin[1]);
        assert_eq!(made.graph.revision(), given.graph.revision());
        let (taken, answers) = if twin[2].flag() {
            (made.adopt(None, 0, &outside, &worker), made.answers())
        } else {
            let taken = given.adopt(Some(&made), 0, &outside, &worker);
            (taken, given.answers())
        };
        assert_eq!(taken, twin[3].flag(), "{twin:?}");
        assert_eq!(answers, [twin[4].number()], "{twin:?}");
    }
}
