//! Which side of a point check grows next, and whether a single-hop read
//! fits its budget before any list is visited.
//!
//! A side a compiled plan fixed grows at once. Otherwise both sides are
//! tried under one doubling budget; a single-hop read whose lists' maintained
//! lengths already exceed the budget is declined without a read, so the only
//! reads a check makes are the ones that grow it.
use std::collections::BTreeSet;

use super::super::relations;
use super::super::{Context, ObservationResult, State};
use super::candidates::INITIAL_EDGE_BUDGET;
use crate::authorization::{
    RelationalAuthorizationObservationAdmission, RelationalAuthorizationTraversal,
    RelationalAuthorizationTraversalSide,
};
use worth_relational_contracts::internal_port::identity::data::record_ids::EntityId;

/// Which sides the next growth step may try, and its first budget. A side a
/// compiled plan fixed grows at once; a step fixed to the other end yields
/// its turn. If the two next steps each point at the other's end, both are
/// probed, so growth always progresses.
pub(super) fn sides(
    backward_next: RelationalAuthorizationTraversalSide,
    forward_next: RelationalAuthorizationTraversalSide,
) -> (bool, bool, usize) {
    use RelationalAuthorizationTraversalSide as Fixed;
    match (backward_next, forward_next) {
        (Fixed::Backward, _) => (true, false, usize::MAX),
        (_, Fixed::Forward) => (false, true, usize::MAX),
        (Fixed::Forward, Fixed::Backward) => (true, true, INITIAL_EDGE_BUDGET),
        (backward, forward) => (
            backward != Fixed::Forward,
            forward != Fixed::Backward,
            INITIAL_EDGE_BUDGET,
        ),
    }
}

/// Whether every list of `layer` along `read` fits `budget` together, from
/// the lists' maintained lengths. An inexact basis has no length to read and
/// lets the budgeted read decide.
pub(super) fn fits<A: RelationalAuthorizationObservationAdmission>(
    execution: &worth_execution::ExecutionRequest<'_, '_>,
    context: &Context<'_, '_>,
    read: &RelationalAuthorizationTraversal,
    layer: &BTreeSet<EntityId>,
    budget: usize,
    state: &mut State<'_, A>,
) -> ObservationResult<bool, A> {
    let mut total = 0_usize;
    for &entity in layer {
        match relations::exact_list_len(execution, context, entity, read, state)? {
            Some(length) => total = total.saturating_add(length),
            None => return Ok(true),
        }
        if total > budget {
            return Ok(false);
        }
    }
    Ok(true)
}
