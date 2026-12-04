//! Closure maintenance: insertion by product, deletion by delete-and-rederive.
//!
//! Every closure edge transition keeps `closure = reach(edges)` with shortest
//! distances:
//!
//! * Inserting `u -> v` adds, for every `x` reaching `u` (or `u` itself) and
//!   every `y` reachable from `v` (or `v` itself), the candidate distance
//!   `d(x, u) + 1 + d(v, y)` (a missing endpoint distance is zero), keeping
//!   the smaller of it and any existing distance. A shortest new path uses
//!   the new edge at most once, so this is exact.
//! * Deleting `u -> v` over-deletes every pair in the same product (the only
//!   pairs a path through the edge can support), then re-derives each target
//!   column `y` by a unit-weight Dijkstra over the remaining edges: a deleted
//!   candidate `x` is seeded from its successors whose distance to `y` is
//!   known (unaffected pairs, or `y` itself), and each settled candidate
//!   relaxes its predecessors. A candidate is restored iff some remaining
//!   path still reaches `y`, with its new shortest distance. No support
//!   counts are kept: a cycle supports itself, and counting would keep it
//!   alive after its last outside path is gone.
//!
//! A commit applies every deletion before any insertion, so each step is one
//! of the two above over exactly the edge set it states, and judges the
//! declared capacity once, on the final closure.
//!
//! Cost: insertion `O(|anc(u)| * |desc(v)|)`; deletion
//! `O(|anc(u)| * |desc(v)| * degree)` over the affected region only.
use super::{ReachabilityRow, RelationReachabilityIndex};
use crate::identity::data::{EntityId, RelationId};
use std::collections::{BTreeMap, BTreeSet};

/// The declared ceiling of one maintained closure.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct ReachabilityCapacity {
    /// Longest shortest path the declaration admits.
    pub maximum_depth: u32,
    /// Most `(from, to)` pairs the closure may hold.
    pub maximum_pairs: u64,
}

/// Why a closure edit stopped. A capacity stop refuses the commit that would
/// exceed the declaration; the closure is then discarded with it.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum ReachabilityClosureStop<E> {
    DepthExceeded { maximum_depth: u32 },
    PairsExceeded { maximum_pairs: u64 },
    Metered(E),
}

/// Work one closure step reports before it runs.
#[derive(Clone, Copy, Debug, Default, Eq, PartialEq)]
pub struct ClosureWork {
    /// Edge, pair and queue visits.
    pub steps: u64,
    /// Pair writes or removals, each in both orders.
    pub pair_edits: u64,
    /// The `(from, to)` pair this step writes or removes, if it edits one:
    /// the descendant range of `from` and the ancestor range of `to` change.
    pub edited: Option<(EntityId, EntityId)>,
}

type Stop<E> = ReachabilityClosureStop<E>;

/// One relation's new closure-graph coordinate (`None`: not a closure edge).
pub type RelationMove = (RelationId, Option<(EntityId, EntityId)>);

/// One kernel step, as the Lean model states it: the edge set it starts
/// from and the closure edge it inserts or deletes.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum ClosureStep {
    Insert(EntityId, EntityId),
    Delete(EntityId, EntityId),
}

/// Sees each step with the index before and after it (tests and the
/// conformance trace); production passes `None` and copies nothing.
pub type StepObserver<'a> =
    Option<&'a mut dyn FnMut(ClosureStep, &RelationReachabilityIndex, &RelationReachabilityIndex)>;

/// Capacity across one commit, judged on its final closure. Pairs are
/// checked as they are written: the removal phase never holds more pairs
/// than the closure it started from, and the insertion phase only adds, so
/// a write past the limit means the final closure is past it too. Depth is
/// checked at the end over every pair written deeper than the limit, since
/// a later insertion in the same commit may shorten it.
pub(super) struct Limits {
    pub(super) capacity: ReachabilityCapacity,
    pub(super) deep: Vec<(EntityId, EntityId)>,
}

impl RelationReachabilityIndex {
    /// Move one relation (see `apply_relations`).
    pub fn apply_relation<E>(
        &mut self,
        relation: RelationId,
        coordinate: Option<(EntityId, EntityId)>,
        capacity: ReachabilityCapacity,
        meter: &mut impl FnMut(ClosureWork) -> Result<(), E>,
    ) -> Result<bool, Stop<E>> {
        self.apply_relations(&[(relation, coordinate)], capacity, meter, None)
    }

    /// Apply one commit's relation moves: every closure edge that leaves the
    /// graph is deleted first (each over an edge set that no longer holds it),
    /// then every new closure edge is inserted, then the capacity is judged on
    /// the final closure. The outcome depends only on the final edge set, not
    /// on the order or shape of the edits. Returns whether the index changed.
    pub fn apply_relations<E>(
        &mut self,
        moves: &[RelationMove],
        capacity: ReachabilityCapacity,
        meter: &mut impl FnMut(ClosureWork) -> Result<(), E>,
        mut observe: StepObserver<'_>,
    ) -> Result<bool, Stop<E>> {
        use super::edges::EdgeTransition;
        let mut limits = Limits {
            capacity,
            deep: Vec::new(),
        };
        let mut changed = false;
        for &(relation, coordinate) in moves {
            steps(meter, 1)?;
            let prior = self.edges.coordinate(relation);
            if prior.is_none() || prior == coordinate {
                continue;
            }
            changed = true;
            let before = observe.is_some().then(|| self.clone());
            if let [Some(EdgeTransition::Deleted(u, v)), _] = self.edges.set(relation, None) {
                self.delete_edge(u, v, &mut limits, meter)?;
                self.observed(&mut observe, before, ClosureStep::Delete(u, v));
            }
        }
        for &(relation, coordinate) in moves {
            steps(meter, 1)?;
            let Some(coordinate) = coordinate else {
                continue;
            };
            if self.edges.coordinate(relation) == Some(coordinate) {
                continue;
            }
            changed = true;
            let before = observe.is_some().then(|| self.clone());
            if let [_, Some(EdgeTransition::Inserted(u, v))] =
                self.edges.set(relation, Some(coordinate))
            {
                self.insert_edge(u, v, &mut limits, meter)?;
                self.observed(&mut observe, before, ClosureStep::Insert(u, v));
            }
        }
        self.settle(&limits, meter)?;
        Ok(changed)
    }

    fn observed(&self, observe: &mut StepObserver<'_>, before: Option<Self>, step: ClosureStep) {
        if let (Some(observe), Some(before)) = (observe.as_mut(), before) {
            observe(step, &before, self);
        }
    }

    /// Refuse when a pair written past the depth limit is still past it.
    pub(super) fn settle<E>(
        &self,
        limits: &Limits,
        meter: &mut impl FnMut(ClosureWork) -> Result<(), E>,
    ) -> Result<(), Stop<E>> {
        steps(meter, limits.deep.len() as u64)?;
        let maximum_depth = limits.capacity.maximum_depth;
        let exceeded = limits.deep.iter().any(|&(from, to)| {
            self.distance(from, to)
                .is_some_and(|depth| depth > maximum_depth)
        });
        if exceeded {
            return Err(Stop::DepthExceeded { maximum_depth });
        }
        Ok(())
    }

    fn insert_edge<E>(
        &mut self,
        u: EntityId,
        v: EntityId,
        limits: &mut Limits,
        meter: &mut impl FnMut(ClosureWork) -> Result<(), E>,
    ) -> Result<(), Stop<E>> {
        let sources = with_zero(u, self.ancestors.get(&u));
        let targets = with_zero(v, self.descendants.get(&v));
        steps(meter, (sources.len() + targets.len()) as u64)?;
        for &(x, dx) in &sources {
            for &(y, dy) in &targets {
                steps(meter, 1)?;
                let candidate = dx.saturating_add(1).saturating_add(dy);
                if self.distance(x, y).is_some_and(|known| known <= candidate) {
                    continue;
                }
                self.write_pair(x, y, candidate, limits, meter)?;
            }
        }
        Ok(())
    }

    fn delete_edge<E>(
        &mut self,
        u: EntityId,
        v: EntityId,
        limits: &mut Limits,
        meter: &mut impl FnMut(ClosureWork) -> Result<(), E>,
    ) -> Result<(), Stop<E>> {
        let sources: BTreeSet<EntityId> = with_zero(u, self.ancestors.get(&u))
            .into_iter()
            .map(|(x, _)| x)
            .collect();
        let targets: Vec<EntityId> = with_zero(v, self.descendants.get(&v))
            .into_iter()
            .map(|(y, _)| y)
            .collect();
        steps(meter, (sources.len() + targets.len()) as u64)?;
        for &x in &sources {
            for &y in &targets {
                steps(meter, 1)?;
                self.remove_pair(x, y, meter)?;
            }
        }
        for &y in &targets {
            self.rederive_column(y, sources.clone(), limits, meter)?;
        }
        Ok(())
    }

    /// Restore the deleted pairs `(x, y)` for every `x` in `pending` that a
    /// remaining path still connects to `y`, at its shortest distance.
    fn rederive_column<E>(
        &mut self,
        y: EntityId,
        mut pending: BTreeSet<EntityId>,
        limits: &mut Limits,
        meter: &mut impl FnMut(ClosureWork) -> Result<(), E>,
    ) -> Result<(), Stop<E>> {
        let mut tentative = BTreeMap::new();
        let mut queue = BTreeSet::new();
        for &x in &pending {
            let mut best: Option<u32> = None;
            for z in self.edges.successors(x) {
                steps(meter, 1)?;
                let known = if z == y {
                    Some(0)
                } else if pending.contains(&z) {
                    None
                } else {
                    self.distance(z, y)
                };
                if let Some(known) = known {
                    let through = known.saturating_add(1);
                    best = Some(best.map_or(through, |best| best.min(through)));
                }
            }
            if let Some(best) = best {
                tentative.insert(x, best);
                queue.insert((best, x));
            }
        }
        while let Some((depth, x)) = queue.pop_first() {
            steps(meter, 1)?;
            pending.remove(&x);
            self.write_pair(x, y, depth, limits, meter)?;
            let through = depth.saturating_add(1);
            let predecessors: Vec<EntityId> = self.edges.predecessors(x).collect();
            for w in predecessors {
                steps(meter, 1)?;
                if !pending.contains(&w) {
                    continue;
                }
                let improves = tentative.get(&w).is_none_or(|known| through < *known);
                if improves {
                    if let Some(known) = tentative.insert(w, through) {
                        queue.remove(&(known, w));
                    }
                    queue.insert((through, w));
                }
            }
        }
        Ok(())
    }

    pub(super) fn write_pair<E>(
        &mut self,
        from: EntityId,
        to: EntityId,
        depth: u32,
        limits: &mut Limits,
        meter: &mut impl FnMut(ClosureWork) -> Result<(), E>,
    ) -> Result<(), Stop<E>> {
        let fresh = self.distance(from, to).is_none();
        if fresh && self.pairs >= limits.capacity.maximum_pairs {
            return Err(Stop::PairsExceeded {
                maximum_pairs: limits.capacity.maximum_pairs,
            });
        }
        if depth > limits.capacity.maximum_depth {
            limits.deep.push((from, to));
        }
        meter(ClosureWork {
            steps: 1,
            pair_edits: 1,
            edited: Some((from, to)),
        })
        .map_err(Stop::Metered)?;
        self.descendants.entry(from).or_default().insert(to, depth);
        self.ancestors.entry(to).or_default().insert(from, depth);
        if fresh {
            self.pairs += 1;
        }
        Ok(())
    }

    fn remove_pair<E>(
        &mut self,
        from: EntityId,
        to: EntityId,
        meter: &mut impl FnMut(ClosureWork) -> Result<(), E>,
    ) -> Result<(), Stop<E>> {
        if self.distance(from, to).is_none() {
            return Ok(());
        }
        meter(ClosureWork {
            steps: 1,
            pair_edits: 1,
            edited: Some((from, to)),
        })
        .map_err(Stop::Metered)?;
        remove_from(&mut self.descendants, from, to);
        remove_from(&mut self.ancestors, to, from);
        self.pairs -= 1;
        Ok(())
    }
}

/// `root` at distance zero, then every other entity of its row.
fn with_zero(root: EntityId, row: Option<&ReachabilityRow>) -> Vec<(EntityId, u32)> {
    std::iter::once((root, 0))
        .chain(
            row.into_iter()
                .flat_map(|row| row.iter())
                .filter(|(entity, _)| **entity != root)
                .map(|(entity, depth)| (*entity, *depth)),
        )
        .collect()
}

fn remove_from(rows: &mut im::OrdMap<EntityId, ReachabilityRow>, near: EntityId, far: EntityId) {
    if let Some(row) = rows.get_mut(&near) {
        row.remove(&far);
        if row.is_empty() {
            rows.remove(&near);
        }
    }
}

pub(super) fn steps<E>(
    meter: &mut impl FnMut(ClosureWork) -> Result<(), E>,
    count: u64,
) -> Result<(), Stop<E>> {
    meter(ClosureWork {
        steps: count,
        pair_edits: 0,
        edited: None,
    })
    .map_err(Stop::Metered)
}
