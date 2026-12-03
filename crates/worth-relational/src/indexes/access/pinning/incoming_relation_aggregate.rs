use super::IndexAccess;
use crate::facade::indexes::{
    DerivedIndexId, IncomingRelationAggregate, IncomingRelationAggregateDenial as Denial,
    IncomingRelationAggregateObservation,
};
use crate::facade::runtime::RelationalPinnedReadAdmissionDenial as Pin;
use crate::identity::data::EntityId;
use crate::snapshots::data::SnapshotHandle;
use worth_execution::ExecutionRequest;

impl IndexAccess<'_> {
    pub fn incoming_relation_aggregate(
        &self,
        execution: &ExecutionRequest<'_, '_>,
        snapshot: &SnapshotHandle,
        index: DerivedIndexId,
        target: EntityId,
    ) -> Result<IncomingRelationAggregate, Denial> {
        self.incoming_relation_aggregate_observation(execution, snapshot, index, target)
            .map(|read| read.aggregate())
    }

    /// Observe a target entry in precisely the generation selected by `snapshot`.
    pub fn incoming_relation_aggregate_observation(
        &self,
        execution: &ExecutionRequest<'_, '_>,
        snapshot: &SnapshotHandle,
        index: DerivedIndexId,
        target: EntityId,
    ) -> Result<IncomingRelationAggregateObservation, Denial> {
        // One native pin selects one definition and one generation. Keep the
        // definition and selection maps funded through their handoff.
        use worth_relational_indexes::internal_port::indexes::access::selected_index::PinnedIndex;
        let node_bytes = (2
            * (11 * std::mem::size_of::<(DerivedIndexId, PinnedIndex)>()
                + 4 * std::mem::size_of::<usize>())) as u64;
        let _pin_funding = execution
            .reserve_retained_memory(node_bytes)
            .map_err(|stop| Denial::Execution(stop.into()))?;
        self.runtime
            .read_truth()
            .pin_read_capability(snapshot, &[index], execution)
            .map_err(|denial| match denial {
                Pin::SnapshotUnavailable => Denial::SnapshotUnavailable,
                Pin::IndexNotInstalled(_) => Denial::IndexUnavailable,
                Pin::Request(cause) => Denial::Execution(cause),
            })?
            .incoming_relation_aggregate_observation(execution, index, target)
    }
}
