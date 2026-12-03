//! Validate the specific aggregate entries a committed read consulted.
use std::collections::BTreeMap;
use worth_execution::ExecutionRequest;
use worth_relational::facade::{
    branch::AdmittedRelationalBranchBasis,
    identity::EntityId,
    indexes::{DerivedIndexId, IncomingRelationAggregateObservation},
    runtime::RelationalRuntime,
};

pub(super) type AggregateEntries =
    BTreeMap<(DerivedIndexId, EntityId), IncomingRelationAggregateObservation>;

/// One point lookup per aggregate scope. Missing index currency refuses reuse.
pub(super) fn entries_hold(
    aggregates: &AggregateEntries,
    execution: &ExecutionRequest<'_, '_>,
    runtime: &RelationalRuntime,
    basis: Option<&AdmittedRelationalBranchBasis>,
) -> bool {
    if aggregates.is_empty() {
        return true;
    }
    let Some(basis) = basis else {
        return false;
    };
    let Ok(snapshot) = runtime
        .snapshots()
        .snapshot_for_observation(&basis.observation())
    else {
        return false;
    };
    let indexes = runtime.index_access();
    let holds = aggregates.iter().all(|(&(index, target), kept)| {
        indexes
            .incoming_relation_aggregate_observation(execution, &snapshot, index, target)
            .is_ok_and(|selected| kept.same_entry(&selected))
    });
    crate::relational_snapshot_release::release_query_snapshot(runtime, &snapshot);
    holds
}
