//! Bounded, cycle-safe reachability over a successor function.

use std::collections::BTreeSet;

use worth_id::EntityId;

use crate::Error;

/// Every entity reachable from `start` by one or more steps of `successors`.
/// `start` is included only when a cycle returns to it.
///
/// Each entity is expanded at most once, so cycles terminate; expanding more
/// than `budget` entities fails closed.
pub(super) fn reach(
    start: EntityId,
    budget: usize,
    mut successors: impl FnMut(EntityId, &mut Vec<EntityId>),
) -> Result<BTreeSet<EntityId>, Error> {
    let mut reached = BTreeSet::new();
    let mut pending = vec![start];
    let mut next = Vec::new();
    let mut expanded = 0usize;
    while let Some(entity) = pending.pop() {
        expanded += 1;
        if expanded > budget {
            return Err(Error::TraversalBudgetExceeded { budget });
        }
        next.clear();
        successors(entity, &mut next);
        for &successor in &next {
            if reached.insert(successor) {
                pending.push(successor);
            }
        }
    }
    Ok(reached)
}
