use worth_store_physical_format::{
    DurablePhysicalRootManifest, PersistedRecordIdentity, RecordAnchorAdvance,
};

use crate::physical_runtime::record_serving::{
    publication::batch::RecordBatchAnchorAdvance, PreparedPhysicalRootProjection,
};
use crate::physical_runtime::{RecordAppendDenial, RecordAppendError};

/// The anchor request of a materialized batch with the digest of the record it
/// names. Captured before the batch is consumed by placement planning.
pub(super) struct PlannedRecordAnchorRequest {
    request: RecordBatchAnchorAdvance,
    record_payload_sha256: [u8; 32],
}

impl PlannedRecordAnchorRequest {
    pub(super) fn capture(
        batch: &crate::physical_runtime::RecordAppendBatch,
    ) -> Result<Option<Self>, RecordAppendError> {
        let Some(request) = batch.anchor_advance.clone() else {
            return Ok(None);
        };
        let record_payload_sha256 =
            batch
                .prepared_record_sha256(request.record_index)
                .ok_or(RecordAppendError::Denied(
                    RecordAppendDenial::InvalidRecordAnchorAdvance,
                ))?;
        Ok(Some(Self {
            request,
            record_payload_sha256,
        }))
    }

    /// Checks the advance against the source root, binds it to the planned
    /// record identity and drops the routes of the records it releases. Any
    /// refusal precedes the WAL append. Returns the released records.
    pub(super) fn bind(
        self,
        source_root: &DurablePhysicalRootManifest,
        root: &mut PreparedPhysicalRootProjection,
    ) -> Result<std::sync::Arc<[PersistedRecordIdentity]>, RecordAppendError> {
        let invalid = || RecordAppendError::Denied(RecordAppendDenial::InvalidRecordAnchorAdvance);
        let record = root
            .recovery_record_identities()
            .nth(usize::from(self.request.record_index))
            .ok_or_else(invalid)?;
        let advance = RecordAnchorAdvance::new(
            self.request.name,
            self.request.expected_generation,
            record,
            self.record_payload_sha256,
        )
        .ok_or_else(invalid)?;
        source_root
            .record_anchors()
            .advanced(advance)
            .map_err(|_| RecordAppendError::Denied(RecordAppendDenial::RecordAnchorConflict))?;
        if self.request.released.contains(&record)
            || self
                .request
                .released
                .windows(2)
                .any(|pair| pair[0] >= pair[1])
        {
            return Err(invalid());
        }
        root.set_record_anchor_advance(advance);
        root.release_anchored_records(&self.request.released);
        Ok(self.request.released)
    }
}

impl super::RecordPublicationDirector {
    /// Charges every released extent as displaced by this publication's root
    /// step, whose source root is the last that routes it. Retirement still
    /// waits until no reader, pin or lease reaches a root at or below it. A
    /// released record the source root does not route refuses the append:
    /// recovery could not verify the step's route delta.
    pub(super) fn note_released_extents(
        &self,
        reader: &crate::physical_runtime::record_serving::access::manifest_routing::ManifestReader<
            '_,
        >,
        allocation: &worth_store_buffer_pool::OperationAllocationGrant,
        source_root: u64,
        mutation: crate::physical_runtime::PhysicalMutationIdentity,
        released: &[PersistedRecordIdentity],
    ) -> Result<(), RecordAppendError> {
        use crate::physical_runtime::durability::RetiredArtifact;
        use worth_store_physical_format::CurrentPhysicalRecordPlacement;
        let mut counters = crate::physical_runtime::record_serving::access::manifest_routing::ManifestDiscoveryCounterSnapshot::default();
        for record in released {
            let placement = reader
                .locate(allocation, *record, &mut counters)
                .map_err(|_| RecordAppendError::Denied(RecordAppendDenial::PublishedLayoutDamaged))?
                .ok_or(RecordAppendError::Denied(
                    RecordAppendDenial::InvalidRecordAnchorAdvance,
                ))?;
            if let CurrentPhysicalRecordPlacement::Extent(extent) = placement {
                self.root_owner.note_displaced(
                    mutation,
                    source_root,
                    RetiredArtifact::Extent {
                        extent: extent.extent().get(),
                        generation: extent.extent_generation(),
                        range: extent.arena_range(),
                    },
                    extent.arena_range().length(),
                );
            }
        }
        Ok(())
    }
}

impl super::RecordPublicationDirector {
    /// Records the birth root of every extent generation `root` places, so a
    /// later displacement of it is protected only by roots that read it.
    pub(super) fn note_extent_births(&self, root: &PreparedPhysicalRootProjection) {
        for placement in root.placements.values() {
            if let worth_store_physical_format::CurrentPhysicalRecordPlacement::Extent(extent) =
                placement
            {
                self.root_owner.note_extent_birth(
                    extent.extent().get(),
                    extent.extent_generation(),
                    root.source_root_generation(),
                );
            }
        }
    }
}
