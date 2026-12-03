pub mod scan;

use super::selected_index::{admit_pinned_generation, PinnedIndexLookup};
use crate::branch::indexes::data::DerivedIndexEntries;
use crate::contracts::identity::data::EntityId;
use crate::contracts::indexes::data::definition::{DerivedIndexId, DerivedIndexKind};
use crate::contracts::indexes::data::incoming_relation_aggregate::{
    IncomingRelationAggregateDenial as Denial, IncomingRelationAggregateObservation,
};
use worth_execution::{ExecutionRequest, WorkCeilingDenial};

/// Read one target's scalar from the generation carried by this pin.
pub fn lookup(
    read: PinnedIndexLookup<'_>,
    execution: &ExecutionRequest<'_, '_>,
    index: DerivedIndexId,
    target: EntityId,
) -> Result<IncomingRelationAggregateObservation, Denial> {
    execution
        .consult()
        .map_err(|stop| Denial::Execution(stop.into()))?;
    let selected = read.selected_index(index);
    let Some(DerivedIndexKind::IncomingRelationFieldAggregate { op, .. }) =
        selected.map(|selected| &selected.definition.kind)
    else {
        return Err(Denial::IndexUnavailable);
    };
    let generation = admit_pinned_generation(selected, || Denial::IndexUnavailable)?;
    let DerivedIndexEntries::IncomingRelationFieldAggregate(generation) = &generation.entries
    else {
        return Err(Denial::IndexUnavailable);
    };
    let entries = &generation.totals;
    let mut result = None;
    execution
        .run_native_with_checkpoint(|context| {
            let comparisons = u64::from(entries.len().checked_ilog2().unwrap_or(0)) + 1;
            result = Some(context.checkpoint(comparisons).map(|()| {
                IncomingRelationAggregateObservation::from_index_entry(
                    index,
                    target,
                    entries.get(&target).and_then(|rows| rows.retain_row(0)),
                    *op,
                )
            }));
        })
        .map_err(|stop| Denial::Execution(stop.into()))?;
    result
        .expect("completed aggregate lookup")
        .map_err(|stop| Denial::Execution(WorkCeilingDenial::Stopped(stop).into()))?
}
