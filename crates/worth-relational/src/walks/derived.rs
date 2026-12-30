//! Walks inside a derived producer. Every entity entered is a tracked read
//! of its directory row, and every adjacency range probed is a tracked
//! range read, recorded even when it holds no edge: adding an edge out of
//! a node that had none re-evaluates the producer, and an edge anywhere
//! the walk never looked never does. A walk enters only entities
//! disclosed with the producer's subject.

use std::ops::RangeInclusive;

use worth_id::EntityId;

use super::{breadth_first, Adjacency, EdgeDirection, WalkLimit};
use crate::rows::{RowKey, SystemCluster};
use crate::schema::{DerivedReads, Unproduced};

struct Tracked<'a, 'r, 'g>(&'a mut DerivedReads<'r, 'g>);

impl Adjacency for Tracked<'_, '_, '_> {
    type Fault = Unproduced;

    fn scan(
        &mut self,
        range: &RangeInclusive<RowKey>,
        each: &mut dyn FnMut(EntityId),
    ) -> Result<(), Unproduced> {
        let key = range.start();
        let direction = if key.cluster() == SystemCluster::RelationOut.id() {
            EdgeDirection::Out
        } else {
            EdgeDirection::In
        };
        self.0
            .check_link_order(key.aspect().get(), direction, Some(key.entity()))?;
        self.0
            .scan_keys(range, |key, _| each(key.item()))
            .map(|_| ())
    }

    /// An entity outside the subject's co-disclosure class reads as absent,
    /// so the walk never enters it, and never reads past it.
    fn admits(&mut self, entity: EntityId) -> Result<bool, Unproduced> {
        self.0.exists(entity)
    }
}

impl DerivedReads<'_, '_> {
    /// Only the adjacent rows, including a self-edge. Records the
    /// adjacency range even when the last edge disappears.
    pub fn neighbors(
        &mut self,
        relation: u32,
        direction: EdgeDirection,
        from: EntityId,
    ) -> Result<Vec<EntityId>, Unproduced> {
        self.check_link_order(relation, direction, None)?;
        let found = super::adjacent(&mut Tracked(self), (relation, direction), from, usize::MAX)?;
        Ok(found.into_steps().into_iter().map(|(_, id)| id).collect())
    }

    /// [`ReadView::walk`](crate::ReadView::walk) from `from` over the
    /// branch's rows, unbounded, tracking every entity and adjacency range
    /// it reads.
    pub fn walk(
        &mut self,
        relation: u32,
        direction: EdgeDirection,
        from: EntityId,
    ) -> Result<Vec<(usize, EntityId)>, Unproduced> {
        self.closure(relation, direction, &[from])
    }

    /// [`ReadView::walk`](crate::ReadView::walk) from every one of
    /// `roots` at once, unbounded, tracked.
    pub fn closure(
        &mut self,
        relation: u32,
        direction: EdgeDirection,
        roots: &[EntityId],
    ) -> Result<Vec<(usize, EntityId)>, Unproduced> {
        self.check_link_order(relation, direction, None)?;
        let every = (WalkLimit::UNBOUNDED, None);
        let walked = breadth_first(&mut Tracked(self), (relation, direction), roots, every)?;
        Ok(walked.into_steps())
    }
}

use crate::schema::TopologicalRank;
use crate::walks::{excluded, Frontier, ReachPlan, ReachSource};
use crate::TraversalLimit;
use worth_value::Value;

impl DerivedReads<'_, '_> {
    /// Both operands must be readable at this producer's actual rank.
    /// Failure to finish is latched even when the callback catches it.
    pub fn reaches(
        &mut self,
        plan: &ReachPlan,
        from: EntityId,
        to: EntityId,
    ) -> Result<bool, crate::Error> {
        // Check the whole declaration before even a reflexive or empty
        // search. An independent edge row has no producer disclosure class.
        if !plan.plain(self.reach_schema()) {
            let reason = "required producers cannot follow identifiable edges in a reach";
            self.refuse_standing(reason);
            return Err(crate::Error::Producer(reason.into()));
        }
        let result = self
            .search(plan, from, to)
            .map_err(|_| crate::Error::Producer("precedence input unavailable".into()))?;
        if let Err(limit) = result {
            self.incomplete(plan.name, limit);
        }
        plan.answer(result)
    }

    fn search(
        &mut self,
        plan: &ReachPlan,
        from: EntityId,
        to: EntityId,
    ) -> Result<Result<bool, TraversalLimit>, Unproduced> {
        let schema = self.reach_schema();
        let rule = plan
            .rule(schema, from, to)
            .map_err(|e| Unproduced::refused(e.to_string()))?;

        if !self.exists(from)? || !self.exists(to)? {
            return Ok(Ok(false));
        }
        if from == to {
            return Ok(Ok(true));
        }
        let Some(owner) = self.reach_owner(rule)? else {
            return Ok(Ok(false));
        };
        for row in [from, to] {
            if self
                .tracked(&crate::rows::out_key(row, rule.owner, owner))?
                .is_none()
            {
                return Ok(Ok(false));
            }
        }
        let valid = self.tracked(&rule.marker(owner))?
            == Some(
                rule.fingerprint()
                    .map_err(|e| Unproduced::refused(e.to_string()))?,
            );
        let cut = if valid {
            let rank = |reads: &mut Self, id| -> Result<Option<u64>, Unproduced> {
                Ok(match reads.get(id, rule.field)?.as_deref() {
                    Some([Value::UInt(n)]) => Some(*n),
                    _ => None,
                })
            };
            let cut = rank(self, to)?;
            if excluded(rank(self, from)?, cut) {
                return Ok(Ok(false));
            }
            cut
        } else {
            None
        };
        plan.search(
            schema,
            TrackedReach {
                reads: self,
                rule,
                owner,
            },
            from,
            to,
            cut,
        )
    }
}

struct TrackedReach<'a, 'r, 'g> {
    reads: &'a mut DerivedReads<'r, 'g>,
    rule: &'a TopologicalRank,
    owner: EntityId,
}

impl ReachSource for TrackedReach<'_, '_, '_> {
    type Fault = Unproduced;
    fn scan_visible(
        &mut self,
        range: &RangeInclusive<RowKey>,
        frontier: &mut Frontier,
        each: &mut dyn FnMut(EntityId),
    ) -> Result<(), Unproduced> {
        self.reads
            .scan_precedence(range, self.rule, self.owner, |id, rank| {
                frontier.visit(id, rank, each)
            })
    }
}
