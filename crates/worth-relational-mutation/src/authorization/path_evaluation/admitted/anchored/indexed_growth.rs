//! Candidate growth across a transitive step answered by its closure.
//!
//! The step's cost is known before any read: a range read of each layer
//! entity costs that range's length, and when the other side's layer is
//! already known at the far end of the step, probing every pair between the
//! two layers costs their product. The cheaper read runs if it fits the
//! growth attempt's budget; otherwise the attempt yields to the other side,
//! exactly as a live step that overruns its budget does.
//!
//! A range read records the range; a probe records each pair it looked up,
//! present or absent. Both are exact loci for the deny argument: a new
//! witness through this step joins a far-side entity it reaches to a near-side
//! entity, so it changes a range that was read or a pair that was probed.
use std::collections::{BTreeMap, BTreeSet};

use super::super::indexed::IndexedStep;
use super::super::transitive::Bounds;
use super::super::{admission, ObservationResult, State};
use super::candidates::RecordedStep;
use crate::authorization::RelationalAuthorizationObservationAdmission;
use worth_relational_contracts::internal_port::identity::data::record_ids::EntityId;

type Grown = Option<(BTreeSet<EntityId>, RecordedStep)>;

/// Grow `layer` across the step. `forward` grows from the principal's side;
/// otherwise the layer is on the scope's side and the step is read against
/// its direction.
pub(super) fn grow<A: RelationalAuthorizationObservationAdmission>(
    execution: &worth_execution::ExecutionRequest<'_, '_>,
    step: IndexedStep<'_>,
    bounds: Bounds,
    forward: bool,
    (layer, opposite): (&BTreeSet<EntityId>, Option<&BTreeSet<EntityId>>),
    budget: &mut usize,
    state: &mut State<'_, A>,
) -> ObservationResult<Grown, A> {
    let side = if forward {
        step.forward()
    } else {
        step.backward()
    };
    let ranges = layer.iter().fold(0_usize, |cost, entity| {
        cost.saturating_add(step.range_len(*entity, side))
    });
    let probes = opposite.map(|opposite| layer.len().saturating_mul(opposite.len()));
    let mut recorded = RecordedStep {
        indexed: true,
        ..RecordedStep::default()
    };
    let mut grown = BTreeSet::new();
    if let (Some(opposite), Some(probes)) = (opposite, probes)
        && probes < ranges
    {
        if probes > *budget {
            return Ok(None);
        }
        *budget -= probes;
        for &near in layer {
            for &far in opposite {
                let (from, to) = if forward { (near, far) } else { (far, near) };
                if step.probe(execution, from, to, bounds, state)? {
                    reach(&mut recorded.reached, from, to, state)?;
                    insert(&mut grown, far, state)?;
                }
            }
        }
        return Ok(Some((grown, recorded)));
    }
    for &near in layer {
        let Some(reached) = step.range(execution, near, side, bounds, budget, state)? else {
            return Ok(None);
        };
        for far in reached {
            let (from, to) = if forward { (near, far) } else { (far, near) };
            reach(&mut recorded.reached, from, to, state)?;
            insert(&mut grown, far, state)?;
        }
    }
    Ok(Some((grown, recorded)))
}

fn reach<A: RelationalAuthorizationObservationAdmission>(
    reached: &mut BTreeMap<EntityId, BTreeSet<EntityId>>,
    from: EntityId,
    to: EntityId,
    state: &mut State<'_, A>,
) -> ObservationResult<(), A> {
    admission::ordered_insert::<A, (EntityId, BTreeSet<EntityId>)>(
        state.admission,
        reached.len(),
        1,
        0,
    )?;
    let targets = reached.entry(from).or_default();
    insert(targets, to, state)?;
    Ok(())
}

fn insert<A: RelationalAuthorizationObservationAdmission>(
    set: &mut BTreeSet<EntityId>,
    entity: EntityId,
    state: &mut State<'_, A>,
) -> ObservationResult<(), A> {
    admission::ordered_insert::<A, EntityId>(state.admission, set.len(), 1, 0)?;
    set.insert(entity);
    Ok(())
}
