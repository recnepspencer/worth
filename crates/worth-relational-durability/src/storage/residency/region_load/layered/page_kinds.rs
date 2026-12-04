//! Capture exactly the kind facts that the resealed head page owns.
use super::*;
use worth_relational_storage::internal_port::storage::data::region_head_pages::slot_facts::HeadPageSlotFacts;
use worth_relational_storage::internal_port::storage::residency::kind_projection::capture_controlled;
use worth_relational_storage::internal_port::storage::substrate::record_arena::history_frontier::HistoryAppendFrontier;

pub(super) fn capture(
    lane: &ReconstructionLane<'_>,
    partition: &PartitionState,
    frontiers: Vec<(u64, HistoryAppendFrontier)>,
    execution: &worth_execution::ExecutionRequest<'_, '_>,
) -> Result<HeadPageSlotFacts, Failure> {
    use crate::storage::residency::region_capture::capture_kinds;
    use worth_relational_storage::internal_port::storage::residency::kind_admission::recover;

    recover(lane, execution, partition.partition_id, |checkpoint, _| {
        Ok(HeadPageSlotFacts {
            frontiers,
            adjacency_kinds: capture_kinds(
                lane,
                &partition.adjacency,
                AdjacencyKindBasis::Current,
                checkpoint,
            )?,
            reverse_adjacency_kinds: capture_kinds(
                lane,
                &partition.reverse_adjacency,
                AdjacencyKindBasis::Current,
                checkpoint,
            )?,
            kind_projection: capture_controlled(
                lane,
                partition,
                AdjacencyKindBasis::Current,
                checkpoint,
            )?,
            history_kind_projection: capture_controlled(
                lane,
                partition,
                AdjacencyKindBasis::Historical,
                checkpoint,
            )?,
        })
    })
}
