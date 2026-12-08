use worth_store_physical_format::{
    DurablePhysicalRootManifest, PersistedRecordIdentity, RecordAnchorAdvance,
};

use crate::physical_runtime::record_serving::{
    publication::batch::RecordBatchAnchorAdvance, PreparedPhysicalRootProjection,
};
use crate::physical_runtime::{RecordAppendDenial, RecordAppendError};

/// The anchor requests of a materialized batch with the digests of the
/// records they name. Captured before the batch is consumed by placement
/// planning; empty requests are `None`.
pub(super) struct PlannedRecordAnchorRequests {
    requests: Vec<(RecordBatchAnchorAdvance, [u8; 32])>,
}

impl PlannedRecordAnchorRequests {
    pub(super) fn capture(
        batch: &crate::physical_runtime::RecordAppendBatch,
    ) -> Result<Option<Self>, RecordAppendError> {
        if batch.anchor_advances.is_empty() {
            return Ok(None);
        }
        let mut requests = Vec::with_capacity(batch.anchor_advances.len());
        for request in &batch.anchor_advances {
            let digest = batch.prepared_record_sha256(request.record_index).ok_or(
                RecordAppendError::Denied(RecordAppendDenial::InvalidRecordAnchorAdvance),
            )?;
            requests.push((request.clone(), digest));
        }
        Ok(Some(Self { requests }))
    }

    /// Checks every advance against the source root, binds each to its
    /// planned record identity and drops the routes of the records they
    /// release. One mismatched generation refuses the whole batch, so no
    /// anchor advances; every refusal precedes the WAL append. Returns the
    /// released records (sorted, unique).
    pub(super) fn bind(
        self,
        source_root: &DurablePhysicalRootManifest,
        root: &mut PreparedPhysicalRootProjection,
    ) -> Result<std::sync::Arc<[PersistedRecordIdentity]>, RecordAppendError> {
        let invalid = || RecordAppendError::Denied(RecordAppendDenial::InvalidRecordAnchorAdvance);
        let records: Vec<_> = root.recovery_record_identities().collect();
        let mut advances = Vec::with_capacity(self.requests.len());
        let mut released = Vec::new();
        for (request, digest) in &self.requests {
            let record = *records
                .get(usize::from(request.record_index))
                .ok_or_else(invalid)?;
            if request.released.windows(2).any(|pair| pair[0] >= pair[1]) {
                return Err(invalid());
            }
            advances.push(
                RecordAnchorAdvance::spanning(
                    request.name,
                    request.expected_generation,
                    request.next_generation,
                    record,
                    *digest,
                )
                .ok_or_else(invalid)?,
            );
            released.extend(request.released.iter().copied());
        }
        released.sort_unstable();
        if released.windows(2).any(|pair| pair[0] == pair[1])
            || advances
                .iter()
                .any(|advance| released.binary_search(&advance.record()).is_ok())
        {
            return Err(invalid());
        }
        source_root
            .record_anchors()
            .advanced_all(&advances)
            .map_err(|_| RecordAppendError::Denied(RecordAppendDenial::RecordAnchorConflict))?;
        let set = crate::physical_runtime::record_serving::RecordAnchorAdvanceSet::new(&advances)
            .ok_or_else(invalid)?;
        root.set_record_anchor_advances(set);
        root.release_anchored_records(&released);
        Ok(released.into())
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
        allocation: &crate::physical_runtime::cache::staging::OperationAllocationGrant,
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
                self.roots.root_owner.note_displaced(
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
                self.roots.root_owner.note_extent_birth(
                    extent.extent().get(),
                    extent.extent_generation(),
                    root.source_root_generation(),
                );
            }
        }
    }
}
