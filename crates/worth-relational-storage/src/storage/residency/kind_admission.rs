//! Original-request admission for publication's historical kind reconstruction.
use super::{
    kind_commitment, kind_projection, RegionContentFailure, RelationalRegionKindCommitment,
};
use crate::storage::data::RelationalStorageUnavailableCause as Cause;
use crate::storage::overlay::PartitionState;
use crate::storage::partition::AdjacencyKindBasis;
use crate::storage::substrate::maintenance::ReconstructionLane;
use worth_relational_contracts::internal_port::storage::substrate::maintenance::work::ChangeWorkOwnerPort as _;
pub mod retained_admission;
#[cfg(test)]
#[path = "kind_admission_tests.rs"]
mod tests;

pub mod maintained;
use super::kind_incremental::RegionKindIndexes;
use crate::storage::substrate::maintenance::{ChangeWork, MaintenanceRefusal, PartitionChange};
use std::sync::Arc;

/// Reconstruct only at a cold trust boundary, under the original request.
pub fn reconstruct(
    lane: &ReconstructionLane<'_>,
    execution: &worth_execution::ExecutionRequest<'_, '_>,
    partition: &PartitionState,
) -> Result<Arc<RegionKindIndexes>, super::RelationalResidencyDemandFailure> {
    recover(lane, execution, partition.partition_id, |checkpoint, _| {
        RegionKindIndexes::capture_controlled(lane, partition, checkpoint).map(Arc::new)
    })
}

/// Composite reconstruction doors share the original-request projection driver.
pub fn recover<T>(
    lane: &ReconstructionLane<'_>,
    execution: &worth_execution::ExecutionRequest<'_, '_>,
    partition: crate::identity::data::PartitionId,
    operation: impl FnOnce(
        &mut kind_projection::ProjectionCheckpoint<'_>,
        &mut kind_projection::ProjectionRetention<'_>,
    ) -> Result<T, Cause>,
) -> Result<T, super::RelationalResidencyDemandFailure> {
    use super::RelationalResidencyDemandFailure as Failure;
    lane.recover(execution, |_, work| {
        maintained::controlled(
            execution,
            &mut |units, bytes| work.prepare(units, bytes),
            operation,
        )
    })
    .map_err(|error| match error {
        maintained::KindMaintenanceError::Admission(MaintenanceRefusal::Execution(cause)) => {
            Failure::Request(cause)
        }
        other => Failure::StorageUnavailable(crate::storage::data::RelationalStorageUnavailable {
            subject: crate::storage::data::RelationalStorageSubject::Region(partition),
            cause: match other {
                maintained::KindMaintenanceError::Storage(cause) => cause,
                _ => Cause::SourceUnavailable,
            },
        }),
    })
}

/// Cost: journal-selected membership paths and newly appended metadata only.
pub(super) fn update(
    execution: &worth_execution::ExecutionRequest<'_, '_>,
    partition: &mut PartitionState,
    previous: &PartitionState,
    prior: &Arc<RegionKindIndexes>,
    journal: &crate::storage::overlay::PartitionMutationJournal,
    change: Option<&PartitionChange>,
) -> Result<Arc<RegionKindIndexes>, RegionContentFailure> {
    let journal = change.map_or(journal, |change| &change.journal);
    if journal.adjacency_slots.is_empty()
        && journal.reverse_adjacency_slots.is_empty()
        && journal.relation_slots.is_empty()
    {
        crate::execution::request_custody::check_request(execution)
            .map_err(RegionContentFailure::Execution)?;
        return Ok(Arc::clone(prior));
    }
    let id = partition.partition_id;
    let mut owner = maintained::KindMaintainer::new(execution, partition, previous);
    let result = ChangeWork::run_phase(execution, "kind_commitment", |work| {
        if change.is_some() {
            work.prepare_route_lookup(1)?;
        }
        owner.apply_journal(prior, journal, work)
    });
    result.map_err(|error| match error {
        maintained::KindMaintenanceError::Admission(MaintenanceRefusal::Execution(cause)) => {
            RegionContentFailure::Execution(cause)
        }
        maintained::KindMaintenanceError::Admission(_) => {
            RegionContentFailure::Storage(crate::storage::data::RelationalStorageUnavailable {
                subject: crate::storage::data::RelationalStorageSubject::Region(id),
                cause: Cause::SourceUnavailable,
            })
        }
        maintained::KindMaintenanceError::Storage(cause) => {
            RegionContentFailure::Storage(crate::storage::data::RelationalStorageUnavailable {
                subject: crate::storage::data::RelationalStorageSubject::Region(id),
                cause,
            })
        }
    })
}

/// One reconstruction engine over owned values. The driver supplies admission.
pub fn normalize_value(
    lane: &ReconstructionLane<'_>,
    partition: &mut PartitionState,
    checkpoint: &mut kind_projection::ProjectionCheckpoint<'_>,
    retain: &mut kind_projection::ProjectionRetention<'_>,
) -> Result<RelationalRegionKindCommitment, Cause> {
    // Admit bounded simultaneous traversal stacks before the first iterator.
    checkpoint(0, 65_536)?;
    let projection = kind_projection::canonical_history_controlled(lane, partition, checkpoint)?;
    kind_projection::rebuild_controlled(
        lane,
        partition,
        &projection,
        AdjacencyKindBasis::Historical,
        checkpoint,
        retain,
    )?;
    let head = kind_projection::capture_controlled(
        lane,
        partition,
        AdjacencyKindBasis::Current,
        checkpoint,
    )?;
    let history = kind_projection::capture_controlled(
        lane,
        partition,
        AdjacencyKindBasis::Historical,
        checkpoint,
    )?;
    Ok(RelationalRegionKindCommitment {
        head: kind_commitment::digest_controlled(lane, &head, checkpoint)?,
        history: kind_commitment::digest_controlled(lane, &history, checkpoint)?,
    })
}
