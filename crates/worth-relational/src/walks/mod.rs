//! General endorelation graph walks: uncapped breadth-first search over one
//! relation from one or more roots, answered in canonical
//! `(distance, EntityId)` order so the same graph walks the same way on
//! every run and every worker count. Each level is sorted before the next
//! is expanded, every entity is visited once, so cycles terminate. A walk
//! only enters entities its reader admits: a view admits what its audience
//! may see, and a derived reader records every entity and every adjacency
//! range it probes, empty or not, as a `worth-signal` dependency.

mod derived;
mod view;

use std::collections::BTreeSet;

use worth_id::EntityId;

use crate::constraints::{in_range, out_range};
use crate::rows::RowKey;

/// Which way a walk follows the relation's edges.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum WalkDirection {
    /// From an edge's source to its target.
    Out,
    /// From an edge's target to its source.
    In,
    /// Both ways.
    Both,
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
trait Adjacency {
    type Fault;
    /// Calls `each` with every neighbour item in `range`.
    fn scan(
        &mut self,
        range: &std::ops::RangeInclusive<RowKey>,
        each: &mut dyn FnMut(EntityId),
    ) -> Result<(), Self::Fault>;
    /// Whether the walk may enter `entity`.
    fn admits(&mut self, entity: EntityId) -> Result<bool, Self::Fault>;
}

/// The canonical breadth-first walk from `roots`: every admitted entity
/// reachable from an admitted root, with its distance, in
/// `(distance, EntityId)` order. Stops expanding once `target` is found.
fn breadth_first<A: Adjacency>(
    reader: &mut A,
    relation: u32,
    direction: WalkDirection,
    roots: &[EntityId],
    target: Option<EntityId>,
) -> Result<Vec<(usize, EntityId)>, A::Fault> {
    let mut seen = BTreeSet::new();
    let mut level = Vec::new();
    for root in roots.iter().copied().collect::<BTreeSet<_>>() {
        if reader.admits(root)? {
            seen.insert(root);
            level.push(root);
        }
    }
    let mut walked = Vec::new();
    let mut distance = 0;
    while !level.is_empty() {
        walked.extend(level.iter().map(|entity| (distance, *entity)));
        if target.is_some_and(|target| level.contains(&target)) {
            break;
        }
        let mut next = BTreeSet::new();
        for entity in &level {
            for range in ranges(*entity, relation, direction) {
                reader.scan(&range, &mut |neighbour| {
                    next.insert(neighbour);
                })?;
            }
        }
        level = Vec::with_capacity(next.len());
        for neighbour in next {
            if !seen.contains(&neighbour) && reader.admits(neighbour)? {
                seen.insert(neighbour);
                level.push(neighbour);
            }
        }
        distance += 1;
    }
    Ok(walked)
}
