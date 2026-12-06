use std::num::NonZeroU64;

use super::{prepared_payload::PreparedRecordPayloadPlan, PreparedPhysicalRootProjection};
use worth_proof::NonEmpty;

mod validation;
use validation::validate;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum SettledRootProjectionMergeDenial {
    SourceRootMismatch,
    PlacementPolicyMismatch,
    ManifestCapacityTransitionMismatch,
    DuplicateRecord,
    DuplicatePayloadManifest,
    OverlappingPayloadManifest,
    DuplicatePlacement,
    DuplicateSegmentUpdate,
    DuplicateDerivedDirectoryUpdate,
    DuplicateBlobPublicationUpdate,
    DuplicateBlobQuarantineUpdate,
    DuplicateRecordAnchorAdvance,
    DuplicateDroppedRecord,
    DropConflictsWithPlacement,
    AllocationBudgetOverflow,
}

pub(in crate::physical_runtime) struct MergedSettledRootProjection {
    prepared: PreparedRecordPayloadPlan,
    allocation_bytes: NonZeroU64,
}

pub(in crate::physical_runtime) struct RejectedSettledRootProjections {
    cause: SettledRootProjectionMergeDenial,
}

impl MergedSettledRootProjection {
    pub(in crate::physical_runtime::record_serving) fn into_parts(
        self,
    ) -> (PreparedRecordPayloadPlan, NonZeroU64) {
        (self.prepared, self.allocation_bytes)
    }
}

impl RejectedSettledRootProjections {
    pub(in crate::physical_runtime) const fn cause(&self) -> SettledRootProjectionMergeDenial {
        self.cause
    }
}

pub(in crate::physical_runtime::record_serving) fn merge_settled_root_projections(
    projections: NonEmpty<PreparedPhysicalRootProjection>,
) -> Result<
    MergedSettledRootProjection,
    (
        NonEmpty<PreparedPhysicalRootProjection>,
        RejectedSettledRootProjections,
    ),
> {
    let allocation_bytes = match validate(&projections) {
        Ok(allocation_bytes) => allocation_bytes,
        Err(cause) => return Err((projections, RejectedSettledRootProjections { cause })),
    };
    let mut projections = projections.into_vec().into_iter();
    let first = projections
        .next()
        .expect("NonEmpty settled root projections contain one member");
    let mut merged = first.into_payload_plan();
    for projection in projections {
        if projection.derived_updates.latest_blob_publication.is_some() {
            merged.derived_updates.latest_blob_publication =
                projection.derived_updates.latest_blob_publication;
        }
        if projection.derived_updates.latest_blob_quarantine.is_some() {
            merged.derived_updates.latest_blob_quarantine =
                projection.derived_updates.latest_blob_quarantine;
        }
        if !projection.derived_updates.record_anchor_advances.is_empty() {
            merged.derived_updates.record_anchor_advances =
                projection.derived_updates.record_anchor_advances;
        }
        if projection.derived_updates.directory.is_some() {
            merged.derived_updates.directory = projection.derived_updates.directory;
            merged.derived_updates.expected_previous_directory =
                projection.derived_updates.expected_previous_directory;
            merged.derived_updates.indexed_through_quarantine =
                projection.derived_updates.indexed_through_quarantine;
            merged.derived_updates.released_directory_rebinding =
                projection.derived_updates.released_directory_rebinding;
        }
        merged
            .arena_reservations
            .extend(projection.arena_reservations);
        merged.records.extend(projection.records);
        merged.drop_records.extend(projection.drop_records);
        merged
            .payload_manifests
            .extend(projection.payload_manifests);
        merged.placements.extend(projection.placements);
        merged.segment_updates.extend(projection.segment_updates);
        merged.segment_removals.extend(projection.segment_removals);
        merged
            .inline_allocations
            .extend(projection.inline_allocations);
        if projection.last_inline_record.is_some() {
            merged.last_inline_record = projection.last_inline_record;
            merged.last_inline_segment = projection.last_inline_segment;
        }
        merged.requires_maintenance_protocol |= projection.requires_maintenance_protocol;
        merged.blob_reuse_source_fence |= projection.blob_reuse_source_fence;
        merge_observation(&mut merged.observation, projection.observation);
    }
    Ok(MergedSettledRootProjection {
        prepared: merged,
        allocation_bytes,
    })
}

fn merge_observation(
    merged: &mut super::super::publication::append_observation::PublicationObservation,
    incoming: super::super::publication::append_observation::PublicationObservation,
) {
    merged.records = merged.records.saturating_add(incoming.records);
    merged.logical_bytes = merged.logical_bytes.saturating_add(incoming.logical_bytes);
    merged.completed_bytes = merged
        .completed_bytes
        .saturating_add(incoming.completed_bytes);
    merged.segment_artifacts = merged
        .segment_artifacts
        .saturating_add(incoming.segment_artifacts);
    merged.extent_artifacts = merged
        .extent_artifacts
        .saturating_add(incoming.extent_artifacts);
    merged.transfer_count = merged
        .transfer_count
        .saturating_add(incoming.transfer_count);
    merged.peak_transfer_width = merged.peak_transfer_width.max(incoming.peak_transfer_width);
    merged.explicit_copy_count = merged
        .explicit_copy_count
        .saturating_add(incoming.explicit_copy_count);
    merged.copied_bytes = merged.copied_bytes.saturating_add(incoming.copied_bytes);
    merged.peak_scratch_bytes = merged.peak_scratch_bytes.max(incoming.peak_scratch_bytes);
    merged.manifest_blocks_read = merged
        .manifest_blocks_read
        .saturating_add(incoming.manifest_blocks_read);
    merged.manifest_comparisons = merged
        .manifest_comparisons
        .saturating_add(incoming.manifest_comparisons);
    merged.manifest_bytes_read = merged
        .manifest_bytes_read
        .saturating_add(incoming.manifest_bytes_read);
}
