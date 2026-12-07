//! The Home checkpoint's staging session: opened before the capture so
//! managed-index chunks are made durable as they are encoded, adopted by the
//! manifest publication, and released when the attempt is refused first.
use super::ApplicationHomeCheckpointDenial as Denial;
use worth_execution::ExecutionRequest;
use worth_store::physical_runtime::{
    AnchoredRecordName, AnchoredRecordPublicationFailure, AnchoredRecords,
    PhysicalMutationDeadline, ServingPhysicalRuntime,
};
use worth_store_relational::RelationalCheckpointStaging;

/// Opens staging to replace the Home anchor at its current generation. The
/// Store first releases whatever an abandoned earlier session left.
pub(super) fn begin(
    serving: &ServingPhysicalRuntime,
    records: &AnchoredRecords<'_>,
    execution: &ExecutionRequest<'_, '_>,
) -> Result<RelationalCheckpointStaging, Denial> {
    let generation = super::SelectedHomeSource::capture(serving, execution)?
        .anchor_generation(serving, execution)?;
    RelationalCheckpointStaging::begin(
        records,
        anchor(),
        generation,
        crate::open::physical_admission::placement(),
        deadline(),
    )
    .map_err(Denial::Publication)
}

/// Refuses a capture whose anchor moved after staging opened.
pub(super) fn require_generation(
    staging: &RelationalCheckpointStaging,
    anchor_generation: u64,
) -> Result<(), Denial> {
    if staging.expected_generation() == anchor_generation {
        Ok(())
    } else {
        Err(Denial::Publication(
            AnchoredRecordPublicationFailure::GenerationConflict {
                current: anchor_generation,
            },
        ))
    }
}

/// Releases the chunks a refused attempt staged and returns its refusal. If
/// the release itself fails, the ledger keeps them for the next `begin` or
/// the reopen's reclamation, which release them before anything is staged.
pub(super) fn release(
    staging: RelationalCheckpointStaging,
    records: &AnchoredRecords<'_>,
    refusal: Denial,
) -> Denial {
    if let Err(failure) = staging.abort(records) {
        drop(failure);
    }
    refusal
}

/// `release` for a step that holds the serving runtime rather than its
/// records. Without records the ledger keeps the chunks for the next `begin`
/// or the reopen's reclamation.
pub(super) fn release_from(
    serving: &ServingPhysicalRuntime,
    staging: RelationalCheckpointStaging,
    refusal: Denial,
) -> Denial {
    match serving.anchored_records() {
        Ok(records) => release(staging, &records, refusal),
        Err(_) => refusal,
    }
}

pub(super) fn anchor() -> AnchoredRecordName {
    AnchoredRecordName::new(crate::registry::CHECKPOINT_ANCHOR).expect("static checkpoint anchor")
}

/// Signal's physical policy, independent of the request's absolute deadline.
pub(super) fn deadline() -> PhysicalMutationDeadline {
    PhysicalMutationDeadline::after_milliseconds(120_000).expect("fixed positive physical policy")
}
