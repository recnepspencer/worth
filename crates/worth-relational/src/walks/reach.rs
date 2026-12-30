//! The bounded boolean interpretation of the shared breadth-first walk.
//! Readers supply only disclosed edges inside the target's rank family.
use super::{breadth_first, Adjacency, EdgeDirection, Route, WalkLimit};
use crate::schema::{Schema, TopologicalRank};
use crate::{Error, RowKey, TraversalLimit};
use std::ops::RangeInclusive;
use worth_id::{EntityId, TableId};

/// Observations made by a scoped reach under one disclosure.
pub enum ReachProbe {
    Rank(EntityId, worth_id::SchemaAspectId),
    Outgoing(EntityId, u32, usize),
}

pub struct ReachPlan {
    pub(crate) name: &'static str,
    table: TableId,
    hops: Vec<(u32, EdgeDirection)>,
    limit: WalkLimit,
    edges: usize,
}

impl ReachPlan {
    pub fn new(
        name: &'static str,
        table: TableId,
        kinds: impl Iterator<Item = u32>,
        (depth, rows, edges): (usize, usize, usize),
    ) -> Self {
        let mut hops = Vec::new();
        for kind in kinds {
            let hop = (kind, EdgeDirection::Out);
            if !hops.contains(&hop) {
                hops.push(hop);
            }
        }
        Self {
            name,
            table,
            hops,
            limit: WalkLimit::new(depth, rows),
            edges,
        }
    }

    /// Required producers can follow only edges disclosed with their endpoints.
    pub(super) fn plain(&self, schema: &Schema) -> bool {
        self.hops.iter().all(|&(kind, _)| {
            schema
                .relation(kind)
                .is_ok_and(|edge| edge.identified().is_none())
        })
    }

    pub(crate) fn rule<'a>(
        &self,
        schema: &'a Schema,
        from: EntityId,
        to: EntityId,
    ) -> Result<&'a TopologicalRank, Error> {
        schema
            .topological_ranks()
            .get(&self.table)
            .filter(|rule| {
                from.table() == self.table
                    && to.table() == self.table
                    && !self.hops.is_empty()
                    && self.hops.iter().all(|(kind, _)| rule.edges.contains(kind))
            })
            .ok_or(Error::Schema("reach outside installed precedence family"))
    }

    pub(crate) fn search<S: ReachSource>(
        &self,
        schema: &Schema,
        source: S,
        from: EntityId,
        to: EntityId,
        cut: Option<u64>,
    ) -> Result<Result<bool, TraversalLimit>, S::Fault> {
        let mut search = Search {
            source,
            frontier: Frontier {
                target: to,
                cut,
                left: self.edges,
                found: false,
                exhausted: false,
            },
        };
        let walked = breadth_first(
            &mut search,
            Route::Union(&self.hops),
            &[from],
            (self.limit, Some(to)),
        )?;
        schema.record_reach(walked.steps().len(), self.edges - search.frontier.left);
        Ok(if walked.depth_cut {
            Err(TraversalLimit::Depth)
        } else if search.frontier.exhausted {
            Err(TraversalLimit::Edges)
        } else if walked.truncated() {
            Err(TraversalLimit::Rows)
        } else {
            Ok(walked.steps().iter().any(|&(_, id)| id == to))
        })
    }

    pub(crate) fn answer(&self, result: Result<bool, TraversalLimit>) -> Result<bool, Error> {
        result.map_err(|limit| Error::ReachIncomplete {
            reach: self.name,
            limit,
        })
    }
}

pub(crate) struct Frontier {
    target: EntityId,
    cut: Option<u64>,
    left: usize,
    found: bool,
    exhausted: bool,
}

impl Frontier {
    /// Called only after admission. The target itself lies on the cut.
    pub(crate) fn visit(
        &mut self,
        id: EntityId,
        rank: Option<u64>,
        each: &mut dyn FnMut(EntityId),
    ) -> bool {
        if self.left == 0 {
            self.exhausted = true;
            return false;
        }
        self.left -= 1;
        self.found = id == self.target;
        if self.found || !excluded(rank, self.cut) {
            each(id);
        }
        !self.found
    }
}

pub(crate) fn excluded(rank: Option<u64>, cut: Option<u64>) -> bool {
    matches!((rank,cut), (Some(r),Some(t)) if r >= t)
}

pub(crate) trait ReachSource {
    type Fault;
    fn scan_visible(
        &mut self,
        range: &RangeInclusive<RowKey>,
        frontier: &mut Frontier,
        each: &mut dyn FnMut(EntityId),
    ) -> Result<(), Self::Fault>;
}

struct Search<S> {
    source: S,
    frontier: Frontier,
}

impl<S: ReachSource> Adjacency for Search<S> {
    type Fault = S::Fault;
    fn scan(
        &mut self,
        range: &RangeInclusive<RowKey>,
        each: &mut dyn FnMut(EntityId),
    ) -> Result<(), S::Fault> {
        self.source.scan_visible(range, &mut self.frontier, each)
    }
    fn admits(&mut self, _: EntityId) -> Result<bool, S::Fault> {
        // Endpoints are checked before search and scan_visible admits hops.
        Ok(true)
    }
    fn truncated(&self) -> bool {
        self.frontier.exhausted
    }
    fn found(&self) -> bool {
        self.frontier.found
    }
}
