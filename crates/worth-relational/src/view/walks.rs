//! Walks on a read view: an entity the audience may not see is never
//! entered, so the walk never passes through it, and neither its
//! reachability, its distance nor its existence shows in the answer. An
//! edge is seen only between two visible entities, and an identified
//! edge only when the audience may also see the row it follows: a hidden
//! edge answers exactly as an absent one.

use std::collections::BTreeSet;
use std::ops::RangeInclusive;

use worth_authz::Disclosure;
use worth_id::EntityId;

use super::lookup::DisclosedLookup;
use super::ReadView;
use crate::rows::{named, out_key, RowKey};
use crate::schema::WalkDirection;
use crate::walks::{adjacent, breadth_first, Adjacency, WalkLimit, Walked};
use crate::Error;

struct Disclosed<'a, 'd> {
    view: &'a ReadView,
    disclosure: &'a Disclosure<'d>,
}

impl Disclosed<'_, '_> {
    /// Whether the audience may follow an edge whose half holds `fields`:
    /// any plain edge, and an identified one whose row it may see.
    fn follows(&mut self, fields: &[worth_value::Value]) -> Result<bool, Error> {
        match named(fields) {
            Some(row) => self.admits(row),
            None => Ok(true),
        }
    }
}

impl Adjacency for Disclosed<'_, '_> {
    type Fault = Error;

    fn scan(
        &mut self,
        range: &RangeInclusive<RowKey>,
        each: &mut dyn FnMut(EntityId),
    ) -> Result<(), Error> {
        let mut halves = Vec::new();
        (self.view.rows()).scan(range, |key, atom| halves.push((key.item(), atom.clone())))?;
        for (neighbour, half) in halves {
            if self.follows(half.cell())? {
                each(neighbour);
            }
        }
        Ok(())
    }

    fn admits(&mut self, entity: EntityId) -> Result<bool, Error> {
        Ok(matches!(
            self.view.locate_in(entity, self.disclosure)?,
            DisclosedLookup::Visible(_)
        ))
    }
}

impl ReadView {
    fn over_relation<R>(
        &self,
        relation: u32,
        read: impl FnOnce(&mut Disclosed<'_, '_>) -> Result<R, Error>,
    ) -> Result<R, Error> {
        self.schema.relation(relation)?;
        self.disclose(|disclosure| {
            read(&mut Disclosed {
                view: self,
                disclosure,
            })
        })
    }

    /// Every visible entity reachable from a visible root over `relation`
    /// within `limit`, each root at distance 0 and every other entity at
    /// its distance from the nearest root, in canonical
    /// `(distance, EntityId)` order. Empty when no root is visible.
    pub fn walk(
        &self,
        (relation, direction): (u32, WalkDirection),
        roots: &[EntityId],
        limit: WalkLimit,
    ) -> Result<Walked, Error> {
        self.over_relation(relation, |reader| {
            breadth_first(reader, (relation, direction), roots, (limit, None))
        })
    }

    /// The visible entities one visible edge of `relation` away from
    /// `from` in `direction`, `from` itself when it has such an edge to
    /// itself, in `EntityId` order, at most `rows` of them. Empty when
    /// `from` is not visible.
    pub fn adjacent(
        &self,
        (relation, direction): (u32, WalkDirection),
        from: EntityId,
        rows: usize,
    ) -> Result<Walked, Error> {
        self.over_relation(relation, |reader| {
            adjacent(reader, (relation, direction), from, rows)
        })
    }

    /// Visible one-hop pairs in source then target order. Each distinct
    /// source uses the remaining entry limit, including a zero limit to
    /// determine whether another visible pair exists.
    pub fn adjacent_many(
        &self,
        route: (u32, WalkDirection),
        sources: &[EntityId],
        rows: usize,
    ) -> Result<(Vec<(EntityId, EntityId)>, bool), Error> {
        self.over_relation(route.0, |reader| {
            let mut pairs = Vec::new();
            for from in sources.iter().copied().collect::<BTreeSet<_>>() {
                let step = adjacent(reader, route, from, rows - pairs.len())?;
                pairs.extend(step.steps().iter().map(|&(_, to)| (from, to)));
                if step.truncated() {
                    return Ok((pairs, true));
                }
            }
            Ok((pairs, false))
        })
    }

    /// Whether the audience sees an edge of `relation` from `from` to
    /// `to`: both ends visible, the edge held, and, for an identified
    /// edge, its row visible. A hidden end or edge answers `false` as an
    /// absent one does.
    pub fn related(&self, relation: u32, from: EntityId, to: EntityId) -> Result<bool, Error> {
        self.over_relation(relation, |reader| {
            if !reader.admits(from)? || !reader.admits(to)? {
                return Ok(false);
            }
            match self.rows().get(&out_key(from, relation, to))? {
                Some(half) => reader.follows(half.cell()),
                None => Ok(false),
            }
        })
    }

    /// Whether `to` is reachable from `from` along `relation`'s edges,
    /// through visible entities and edges only.
    pub fn reaches(&self, relation: u32, from: EntityId, to: EntityId) -> Result<bool, Error> {
        let walked = self.over_relation(relation, |reader| {
            let stop = (WalkLimit::UNBOUNDED, Some(to));
            breadth_first(reader, (relation, WalkDirection::Out), &[from], stop)
        })?;
        Ok(walked.steps().iter().any(|(_, entity)| *entity == to))
    }
}
