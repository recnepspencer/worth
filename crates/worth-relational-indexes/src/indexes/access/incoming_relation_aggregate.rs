pub mod scan;

use super::selected_index::{admit_pinned_generation, PinnedIndexLookup};
use crate::branch::indexes::data::DerivedIndexEntries;
use crate::contracts::identity::data::EntityId;
use crate::contracts::indexes::data::definition::{DerivedIndexId, DerivedIndexKind};
use crate::contracts::indexes::data::incoming_relation_aggregate::{
    IncomingRelationAggregate, IncomingRelationAggregateDenial as Denial,
};
use worth_execution::{ExecutionRequest, WorkCeilingDenial};

/// Read one target's scalar from the generation carried by this pin.
pub fn lookup(
    read: PinnedIndexLookup<'_>,
    execution: &ExecutionRequest<'_, '_>,
    index: DerivedIndexId,
    target: EntityId,
) -> Result<IncomingRelationAggregate, Denial> {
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
                execution.record_read_work(worth_execution::ReadWorkKind::IndexEntry);
                entries
                    .get(&target)
                    .and_then(|rows| rows.get(0))
                    .copied()
                    .unwrap_or_default()
                    .evaluate(*op)
            }));
        })
        .map_err(|stop| Denial::Execution(stop.into()))?;
    result
        .expect("completed aggregate lookup")
        .map_err(|stop| Denial::Execution(WorkCeilingDenial::Stopped(stop).into()))?
}
