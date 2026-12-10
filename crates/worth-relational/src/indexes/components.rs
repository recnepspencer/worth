//! Orbits: the connected component of an entity under one relation, walked
//! breadth-first in both directions with a size limit.

use std::collections::{BTreeSet, VecDeque};

use worth_id::{usize_to_u64, EntityId};

use crate::Error;

/// The component holding `start`, or `None` once it exceeds `limit`.
/// `neighbors` appends the entities one edge away in either direction.
pub(crate) fn component_of(
    start: EntityId,
    limit: u64,
    mut neighbors: impl FnMut(EntityId, &mut Vec<EntityId>) -> Result<(), Error>,
) -> Result<Option<BTreeSet<EntityId>>, Error> {
    let mut seen = BTreeSet::from([start]);
    let mut todo = VecDeque::from([start]);
    let mut next = Vec::new();
    while let Some(entity) = todo.pop_front() {
        next.clear();
        neighbors(entity, &mut next)?;
        for &other in &next {
            if seen.insert(other) {
                if usize_to_u64(seen.len()) > limit {
                    return Ok(None);
                }
                todo.push_back(other);
            }
        }
    }
    Ok(Some(seen))
}
