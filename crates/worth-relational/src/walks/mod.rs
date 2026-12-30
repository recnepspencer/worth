//! General relation graph walks: breadth-first search from one or more
//! roots, over a relation, a union or a path of relations, answered in
//! canonical `(distance, EntityId)` order so the same graph walks the same
//! way on every run and every worker count. Each level is sorted before
//! the next is expanded. A walk over one relation visits every entity
//! once, so cycles terminate and a diamond is entered once; a path walk
//! visits each entity once per level and ends with its path, so it
//! reaches exactly the rows its hops compose to. A [`WalkLimit`] bounds
//! how deep a walk goes and how many entities it reaches. A walk only enters entities its reader admits: a
//! view admits what its audience may see, and a derived reader records
//! every entity and every adjacency range it probes, empty or not, as a
//! `worth-signal` dependency.

mod derived;
mod draft;
mod reach;
pub(crate) use reach::{excluded, Frontier, ReachSource};
pub use reach::{ReachPlan, ReachProbe};

use std::collections::BTreeSet;

use worth_id::EntityId;

use crate::rows::{in_range, out_range, RowKey};
use crate::schema::EdgeDirection;

pub(crate) use draft::{draft_path, draft_reaches, PathMemo};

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
/// out an entity within the depth bound or an edge budget stopped expansion.
#[derive(Clone, Debug, Default, Eq, PartialEq)]
pub struct Walked {
    steps: Vec<(usize, EntityId)>,
    truncated: bool,
    depth_cut: bool,
}

impl Walked {
    pub fn steps(&self) -> &[(usize, EntityId)] {
        &self.steps
    }

    pub fn into_steps(self) -> Vec<(usize, EntityId)> {
        self.steps
    }

    /// Whether a visible row or edge was omitted by a budget.
    pub fn truncated(&self) -> bool {
        self.truncated
    }

    /// Takes `entity` at `distance` if the row bound has room; otherwise
    /// marks the walk truncated. Answers whether it was taken.
    pub(crate) fn take(&mut self, (distance, entity): (usize, EntityId), limit: WalkLimit) -> bool {
        if self.steps.len() >= limit.rows {
            self.truncated = true;
            return false;
        }
        self.steps.push((distance, entity));
        true
    }
}

/// What each level of a walk expands along.
#[derive(Clone, Copy, Debug)]
pub(crate) enum Route<'a> {
    /// One relation one way at every level; each entity is entered once,
    /// at its distance from the nearest root.
    Along((u32, EdgeDirection)),
    /// Expand every relation at each level with a single visited set.
    Union(&'a [(u32, EdgeDirection)]),
    /// Level `d` expands along hop `d` of the path, and the walk ends
    /// with it. Each level is its own set: an entity a cycle brings back
    /// is entered again one level on, never twice in one level.
    Path(&'a [(u32, EdgeDirection)]),
}

impl Route<'_> {
    fn hops(&self, distance: usize) -> &[(u32, EdgeDirection)] {
        match self {
            Self::Along(hop) => std::slice::from_ref(hop),
            Self::Union(hops) => hops,
            Self::Path(hops) => hops.get(distance).map_or(&[], std::slice::from_ref),
        }
    }
}

impl From<(u32, EdgeDirection)> for Route<'_> {
    fn from((relation, direction): (u32, EdgeDirection)) -> Self {
        Self::Along((relation, direction))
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
    /// A target search can finish partway through a range.
    fn found(&self) -> bool {
        false
    }
    /// A budgeted reader stopped at a visible edge it could not take.
    fn truncated(&self) -> bool {
        false
    }
}

/// One sorted, distinct level. Linear paths (including a single root)
/// need no tree allocation. Keep the least candidate inline so a fork
/// still drains in exactly the same order as a single ordered set.
#[derive(Default)]
struct Level {
    least: Option<EntityId>,
    rest: BTreeSet<EntityId>,
}

impl Level {
    fn insert(&mut self, mut entity: EntityId) {
        let least = self.least.get_or_insert(entity);
        if *least != entity {
            if entity < *least {
                std::mem::swap(least, &mut entity);
            }
            self.rest.insert(entity);
        }
    }

    fn ordered(self) -> impl Iterator<Item = EntityId> {
        self.least.into_iter().chain(self.rest)
    }
}

/// Every neighbour of `entity` in `direction` the reader may follow, once
/// each, in `EntityId` order; not yet judged admitted.
fn neighbours<A: Adjacency>(
    reader: &mut A,
    relation: u32,
    direction: EdgeDirection,
    entity: EntityId,
    found: &mut Level,
) -> Result<(), A::Fault> {
    let mut add = |neighbour| {
        found.insert(neighbour);
    };
    if matches!(direction, EdgeDirection::Out | EdgeDirection::Both) {
        reader.scan(&out_range(entity, relation), &mut add)?;
        if reader.truncated() {
            return Ok(());
        }
    }
    if matches!(direction, EdgeDirection::In | EdgeDirection::Both) {
        reader.scan(&in_range(entity, relation), &mut add)?;
    }
    Ok(())
}

/// The canonical breadth-first walk from `roots` along `route` within
/// `limit`: every admitted entity reachable from an admitted root, with
/// its distance, in `(distance, EntityId)` order. Stops expanding once
/// `target` is found.
pub(crate) fn breadth_first<'r, A: Adjacency>(
    reader: &mut A,
    route: impl Into<Route<'r>>,
    roots: &[EntityId],
    (limit, target): (WalkLimit, Option<EntityId>),
) -> Result<Walked, A::Fault> {
    let route = route.into();
    let mut walked = Walked::default();
    let mut seen = BTreeSet::new();
    let mut candidates = Level::default();
    for &root in roots {
        candidates.insert(root);
    }
    let mut distance = 0;
    loop {
        let start = walked.steps.len();
        for entity in candidates.ordered() {
            if seen.contains(&entity) || !reader.admits(entity)? {
                continue;
            }
            // A boolean search must distinguish a closed tail at the
            // depth bound from an unvisited next level.
            if distance > limit.depth {
                walked.depth_cut = true;
                return Ok(walked);
            }
            if !walked.take((distance, entity), limit) {
                break;
            }
            if target == Some(entity) {
                return Ok(walked);
            }
            // A path deduplicates within a level only, which the
            // candidate set already guarantees.
            if let Route::Along(_) | Route::Union(_) = route {
                seen.insert(entity);
            }
        }
        let level = walked.steps.get(start..).unwrap_or_default();
        let hops = route.hops(distance);
        if walked.truncated
            || (target.is_none() && distance >= limit.depth)
            || level.is_empty()
            || hops.is_empty()
        {
            return Ok(walked);
        }
        candidates = Level::default();
        'expand: for &(_, entity) in level {
            for &(relation, direction) in hops {
                neighbours(reader, relation, direction, entity, &mut candidates)?;
                if reader.found() {
                    break 'expand;
                }
                if reader.truncated() {
                    // Return the sorted part of the next level already reached.
                    walked.truncated = true;
                    break 'expand;
                }
            }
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
    (relation, direction): (u32, EdgeDirection),
    from: EntityId,
    rows: usize,
) -> Result<Walked, A::Fault> {
    let mut walked = Walked::default();
    if !reader.admits(from)? {
        return Ok(walked);
    }
    let limit = WalkLimit::new(1, rows);
    let mut found = Level::default();
    neighbours(reader, relation, direction, from, &mut found)?;
    for neighbour in found.ordered() {
        if reader.admits(neighbour)? && !walked.take((1, neighbour), limit) {
            break;
        }
    }
    Ok(walked)
}
