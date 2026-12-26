//! A toy law, closed spans of integers on numbered floors, and a host that
//! keeps its own index of where each row lies, as a store keeps a grid.

use std::collections::BTreeMap;

use worth_id::Stamp;
use worth_ptree::{CountAndMaxStamp, Crossing, Edit, HeapNodeStore, PTree, RegionLaw};
use worth_signal::{
    Batch, Graph, Invalidation, NodeId, OutsidePhase, Pending, Reads, RowChange, SettleReport,
    SettledRead, Signal, SourceId,
};

use crate::{serial, stamp, Cell};

/// `floor`, then the first and last point watched.
#[derive(Clone, Debug, Eq, PartialEq)]
pub(crate) struct Span {
    pub floor: u64,
    pub low: i64,
    pub high: i64,
}

pub(crate) fn span(floor: u64, low: i64, high: i64) -> Span {
    Span { floor, low, high }
}

/// The floors and points a subtree of spans can reach.
#[derive(Clone, Debug, Eq, PartialEq)]
pub(crate) struct Reach {
    floors: (u64, u64),
    points: (i64, i64),
}

#[derive(Clone, Debug, Eq, PartialEq)]
pub(crate) struct Spans;

impl RegionLaw for Spans {
    type Place = (u64, i64);
    type Region = Span;
    type Image = (u64, i64);
    type Cover = Reach;

    fn place(region: &Span) -> (u64, i64) {
        (region.floor, region.low)
    }

    fn cover(region: &Span) -> Reach {
        Reach {
            floors: (region.floor, region.floor),
            points: (region.low, region.high),
        }
    }

    fn join(a: &Reach, b: &Reach) -> Reach {
        Reach {
            floors: (a.floors.0.min(b.floors.0), a.floors.1.max(b.floors.1)),
            points: (a.points.0.min(b.points.0), a.points.1.max(b.points.1)),
        }
    }

    fn may_enter((floor, at): &(u64, i64), cover: &Reach) -> bool {
        (cover.floors.0..=cover.floors.1).contains(floor)
            && (cover.points.0..=cover.points.1).contains(at)
    }

    fn holds((floor, at): &(u64, i64), region: &Span) -> bool {
        *floor == region.floor && (region.low..=region.high).contains(at)
    }

    fn crosses(before: Option<&(u64, i64)>, after: Option<&(u64, i64)>, region: &Span) -> bool {
        let inside = |image: Option<&(u64, i64)>| image.is_some_and(|at| Self::holds(at, region));
        inside(before) != inside(after)
    }
}

pub(crate) type SpanGraph = Graph<u64, i64, Cell, HeapNodeStore, Spans>;
type SpanReads<'g> = Reads<'g, u64, i64, Cell, HeapNodeStore, Spans>;

/// Where a row lies: its floor and its point.
pub(crate) type At = Option<(u64, i64)>;

pub(crate) fn moved(before: At, after: At) -> Crossing<Spans> {
    Crossing { before, after }
}

/// One commit's evidence, as a host retains it for a proposal's proof.
pub(crate) struct Written {
    pub crossings: Vec<(SourceId, Crossing<Spans>)>,
    pub keys: Vec<(SourceId, u64)>,
}

impl Written {
    pub fn phase(&self) -> OutsidePhase<'_, u64, Spans> {
        OutsidePhase {
            crossings: &self.crossings,
            keys: &self.keys,
        }
    }
}

/// A graph whose readers each answer the sum of the row ids in one span,
/// looked up in the host's index outside the graph.
#[derive(Clone)]
pub(crate) struct Plane {
    pub graph: SpanGraph,
    pub source: SourceId,
    pub readers: BTreeMap<NodeId, Span>,
    index: BTreeMap<u64, (u64, i64)>,
    rows: PTree<u64, Cell, CountAndMaxStamp>,
    seq: u64,
}

impl Plane {
    pub fn new() -> Self {
        let mut graph = SpanGraph::new();
        let rows = PTree::new(HeapNodeStore::new());
        let source = graph.add_source(rows.clone()).unwrap();
        Self {
            graph,
            source,
            readers: BTreeMap::new(),
            index: BTreeMap::new(),
            rows,
            seq: 0,
        }
    }

    pub fn watch(&mut self, span: Span) -> NodeId {
        let node = self.graph.add(Signal::derive(|_| Ok(0))).unwrap();
        self.readers.insert(node, span);
        node
    }

    /// What `span` answers over the host's index.
    pub fn sum(&self, span: &Span) -> i64 {
        let inside = self.index.iter().filter(|(_, at)| Spans::holds(at, span));
        inside.map(|(id, _)| *id as i64).sum()
    }

    /// The host's lookup: the region is a read even when it finds nothing.
    pub fn probe(&self, node: NodeId, reads: &mut SpanReads<'_>) -> Result<(i64, ()), Pending> {
        let span = self.readers[&node].clone();
        let found = self.sum(&span);
        reads.region(self.source, span)?;
        Ok((found, ()))
    }

    /// Moves each row to its new place in one commit.
    pub fn write(&mut self, moves: &[(u64, At)]) -> (Invalidation<Spans>, Written) {
        self.seq += 1;
        let at = stamp(self.seq);
        let (mut edits, mut changes) = (Vec::new(), Vec::new());
        let mut crossings = Vec::new();
        for &(key, after) in moves {
            let before = match after {
                Some(place) => {
                    edits.push(Edit::Put(
                        key,
                        Cell {
                            value: place.1,
                            stamp: at,
                        },
                    ));
                    changes.push(RowChange::Written { key });
                    self.index.insert(key, place)
                }
                None => {
                    edits.push(Edit::Remove(key));
                    changes.push(RowChange::Removed { key });
                    self.index.remove(&key)
                }
            };
            crossings.push(moved(before, after));
        }
        self.rows = self.rows.edit_batch(edits).unwrap();
        let mut batch = Batch::new();
        batch.rows(self.source, self.rows.clone(), changes);
        batch.crossings(self.source, crossings.clone());
        let invalidation = self.graph.commit(at, batch).unwrap();
        let written = Written {
            crossings: crossings.into_iter().map(|c| (self.source, c)).collect(),
            keys: moves.iter().map(|(key, _)| (self.source, *key)).collect(),
        };
        (invalidation, written)
    }

    /// Runs every dirty reader of a span once; the readers run, in order.
    pub fn settle(&mut self) -> (SettleReport<i64>, Vec<NodeId>) {
        let nodes: Vec<NodeId> = self.readers.keys().copied().collect();
        let mut graph = self.graph.clone();
        let (report, ran) = graph
            .settle_wave(&nodes, &serial(), |node, reads| self.probe(node, reads))
            .unwrap();
        self.graph = graph;
        (report, ran.into_iter().map(|(node, ())| node).collect())
    }

    /// Every reader's settled answer equals one computed from scratch.
    pub fn assert_scratch(&self) {
        for (node, span) in &self.readers {
            let answer = self.graph.peek(*node).unwrap();
            assert_eq!(answer, Some(&self.sum(span)), "{span:?}");
        }
    }

    pub fn reads(&self, node: NodeId) -> Vec<SettledRead<u64, Spans>> {
        self.graph.recorded_reads(node).unwrap().collect()
    }

    /// Offers `node` a computation proved clear elsewhere: whether it was
    /// taken, or else what running it here answers.
    pub fn adopt(
        &mut self,
        node: NodeId,
        value: i64,
        clear: &worth_signal::ReadsClear<'_, u64, i64, Cell, HeapNodeStore, Spans>,
    ) -> bool {
        let clock = self.graph.clock();
        let mut graph = std::mem::take(&mut self.graph);
        let (_, taken) = graph
            .settle_wave(&[node], &serial(), |node, reads| {
                if reads.replay_exact(clock, clear) {
                    return Ok((value, true));
                }
                self.probe(node, reads).map(|(found, ())| (found, false))
            })
            .unwrap();
        self.graph = graph;
        taken[0].1
    }

    pub fn revision(&self) -> Stamp {
        self.graph.revision()
    }
}
