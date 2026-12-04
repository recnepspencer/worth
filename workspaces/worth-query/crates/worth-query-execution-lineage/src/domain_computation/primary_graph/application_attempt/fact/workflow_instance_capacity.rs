use worth_relational::facade::identity::{EntityId, KindId};

use super::{
    image::FactReadImage, source_currentness::comparison::workflow::workflow_capacity_equal,
    WorthQueryApplicationObservedRelation, WorthQuerySourceCurrentnessFailure,
};

pub fn remains_equal(
    runtime: &worth_relational::facade::runtime::RelationalRuntime,
    execution: &worth_execution::ExecutionRequest<'_, '_>,
    snapshot: &worth_relational::facade::snapshots::SnapshotHandle,
    relation_kind: KindId,
    lineage: EntityId,
    maximum_instances: usize,
    expected: &[WorthQueryApplicationObservedRelation],
) -> Result<bool, worth_query_execution_contracts::facade::WorthQueryApplicationAttemptDenial> {
    let image = FactReadImage {
        runtime,
        before: snapshot,
        applied: None,
    };
    match workflow_capacity_equal(
        &image,
        execution,
        relation_kind,
        lineage,
        maximum_instances,
        expected,
    ) {
        Err(
            WorthQuerySourceCurrentnessFailure::WorkBudgetExceeded
            | WorthQuerySourceCurrentnessFailure::Unavailable,
        ) => Ok(false),
        result => result.map_err(|stop| {
            super::effect_support::comparison_stop(stop, "workflow instance capacity")
        }),
    }
}
