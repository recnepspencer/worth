//! General relation graph walks: breadth-first search over one relation
//! from one or more roots, answered in canonical `(distance, EntityId)`
//! order so the same graph walks the same way on every run and every
//! worker count. Each level is sorted before the next is expanded, and
//! every entity is visited once, so cycles terminate and a diamond is
//! entered once. A [`WalkLimit`] bounds how deep a walk goes and how many
//! entities it reaches. A walk only enters entities its reader admits: a
//! view admits what its audience may see, and a derived reader records
//! every entity and every adjacency range it probes, empty or not, as a
//! `worth-signal` dependency.

mod derived;
mod draft;

use std::collections::BTreeSet;

use worth_id::EntityId;

use crate::rows::{in_range, out_range, RowKey};
use crate::schema::WalkDirection;

pub(crate) use draft::{draft_orbit_within, draft_reaches};

/// How far a walk reaches: at most `depth` edges from its nearest root,
/// and at most `rows` entities in all, roots included.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct WalkLimit {
    depth: usize,
    rows: usize,
}

impl WalkLimit {
    /// No bound: every reachable entity.
    pub const UNBOUNDED: Self = Self::new(usize::MAX, usize::MAX);

    pub const fn new(depth: usize, rows: usize) -> Self {
        Self { depth, rows }
    }

    pub const fn depth(self) -> usize {
        self.depth
    }

    pub const fn rows(self) -> usize {
        self.rows
    }
}

/// What a walk reached: each entity with its distance from the nearest
/// root, in `(distance, EntityId)` order, and whether the row bound left
/// out an entity within the depth bound. What is left out is always a
/// suffix of the complete answer in that order.
#[derive(Clone, Debug, Default, Eq, PartialEq)]
pub struct Walked {
    steps: Vec<(usize, EntityId)>,
    truncated: bool,
}

impl Walked {
    pub fn steps(&self) -> &[(usize, EntityId)] {
        &self.steps
    }

    pub fn into_steps(self) -> Vec<(usize, EntityId)> {
        self.steps
    }

    /// Whether the row bound stopped the walk before an entity within the
    /// depth bound was reached.
    pub fn truncated(&self) -> bool {
        self.truncated
    }

    /// Takes `entity` at `distance` if the row bound has room; otherwise
    /// marks the walk truncated. Answers whether it was taken.
    fn take(&mut self, (distance, entity): (usize, EntityId), limit: WalkLimit) -> bool {
        if self.steps.len() >= limit.rows {
            self.truncated = true;
            return false;
        }
        self.steps.push((distance, entity));
        true
    }
}

/// The adjacency ranges `entity` has in `direction` over `relation`, each
/// a key range whose rows' items are the neighbours.
fn ranges(
    entity: EntityId,
    relation: u32,
    direction: WalkDirection,
) -> Vec<std::ops::RangeInclusive<RowKey>> {
    match direction {
        WalkDirection::Out => vec![out_range(entity, relation)],
        WalkDirection::In => vec![in_range(entity, relation)],
        WalkDirection::Both => vec![out_range(entity, relation), in_range(entity, relation)],
    }
}

/// What a walk reads.
pub(crate) trait Adjacency {
    type Fault;
    /// Calls `each` with the neighbour of every edge in `range` the reader
    /// may follow.
    fn scan(
        &mut self,
        range: &std::ops::RangeInclusive<RowKey>,
        each: &mut dyn FnMut(EntityId),
    ) -> Result<(), Self::Fault>;
    /// Whether the walk may enter `entity`.
    fn admits(&mut self, entity: EntityId) -> Result<bool, Self::Fault>;
}

/// Every neighbour of `entity` in `direction` the reader may follow, once
/// each, in `EntityId` order; not yet judged admitted.
fn neighbours<A: Adjacency>(
    reader: &mut A,
    relation: u32,
    direction: WalkDirection,
    entity: EntityId,
) -> Result<BTreeSet<EntityId>, A::Fault> {
    let mut found = BTreeSet::new();
    for range in ranges(entity, relation, direction) {
        reader.scan(&range, &mut |neighbour| {
            found.insert(neighbour);
        })?;
    }
    Ok(found)
}

/// The canonical breadth-first walk from `roots` within `limit`: every
/// admitted entity reachable from an admitted root, with its distance, in
/// `(distance, EntityId)` order. Stops expanding once `target` is found.
pub(crate) fn breadth_first<A: Adjacency>(
    reader: &mut A,
    (relation, direction): (u32, WalkDirection),
    roots: &[EntityId],
    (limit, target): (WalkLimit, Option<EntityId>),
) -> Result<Walked, A::Fault> {
    let mut walked = Walked::default();
    let mut seen = BTreeSet::new();
    let mut candidates: BTreeSet<EntityId> = roots.iter().copied().collect();
    let mut distance = 0;
    loop {
        let mut level = Vec::new();
        for entity in candidates {
            if seen.contains(&entity) || !reader.admits(entity)? {
                continue;
            }
            if !walked.take((distance, entity), limit) {
                break;
            }
            seen.insert(entity);
            level.push(entity);
        }
        let found = target.is_some_and(|target| level.contains(&target));
        if level.is_empty() || walked.truncated || found || distance >= limit.depth {
            return Ok(walked);
        }
        candidates = BTreeSet::new();
        for entity in &level {
            candidates.extend(neighbours(reader, relation, direction, *entity)?);
        }
        distance += 1;
    }
}

/// The admitted neighbours of `from` one edge away in `direction`, `from`
/// itself among them when it has an edge to itself, each at distance 1 in
/// `EntityId` order, at most `rows` of them. Empty when `from` is not
/// admitted.
pub(crate) fn adjacent<A: Adjacency>(
    reader: &mut A,
    (relation, direction): (u32, WalkDirection),
    from: EntityId,
    rows: usize,
) -> Result<Walked, A::Fault> {
    let mut walked = Walked::default();
    if !reader.admits(from)? {
        return Ok(walked);
    }
    let limit = WalkLimit::new(1, rows);
    for neighbour in neighbours(reader, relation, direction, from)? {
        if reader.admits(neighbour)? && !walked.take((1, neighbour), limit) {
            break;
        }
    }
    Ok(walked)
}
