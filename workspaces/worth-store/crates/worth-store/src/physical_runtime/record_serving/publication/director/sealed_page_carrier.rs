//! The records that carry a repack of a generation with nothing live.
//!
//! Every WAL member carries at least one record: recovery's redo plan
//! decides each member's fate through its page decisions, so a member that
//! only removes pages would have none. A repack of an empty sealed generation
//! therefore relocates the live records of the root's inline tail generation
//! to a fresh page of the tail segment and vacates that generation in the
//! same step, an ordinary relocation whose member carries every page removal
//! in its canonical recovery projection. Only routed records move: the tail
//! page itself is never copied forward, since it may hold slots an earlier
//! anchored replacement released, which no later member can witness. The
//! step costs what the one-page tail copy it replaces cost (one generation
//! file for another, the same routes moved) and leaves no empty generation
//! behind. A tail generation of several pages (a large batch) moves only its
//! tail record and stays, so a repack never relocates a dense batch.

use worth_store_physical_format::{
    decode_inline_record, CurrentPhysicalRecordPlacement, DurablePhysicalRootManifest,
};

use super::super::rewrite_pages::load_selected_page;
use super::RecordPublicationDirector;
use crate::physical_runtime::record_serving::access::manifest_routing::{
    ManifestDiscoveryCounterSnapshot, ManifestReader,
};
use crate::physical_runtime::record_serving::access::segment_membership::SegmentMembershipReader;
use crate::physical_runtime::record_serving::planning::batch_placement::MaterializedInlineInput;
use crate::physical_runtime::record_serving::residency::serving_artifacts::ServingRecordArtifacts;
use crate::physical_runtime::record_serving::{RecordAppendDenial, RecordAppendError};
use crate::physical_runtime::SealedGeneration;

fn damaged() -> RecordAppendError {
    RecordAppendError::Denied(RecordAppendDenial::PublishedLayoutDamaged)
}

/// The carrier record and the generation it is read from.
pub(super) struct RepackCarrier {
    pub(super) input: MaterializedInlineInput,
    pub(super) generation: SealedGeneration,
}

/// What a repack of an empty generation relocates, and the tail generation
/// it vacates with it (pages and file bytes) when every live record moves.
pub(super) struct CarriedRelocation {
    pub(super) relocated: Vec<MaterializedInlineInput>,
    pub(super) vacated: Option<(SealedGeneration, Vec<worth_store_physical_format::SegmentPageKey>, u64)>,
}

impl RecordPublicationDirector {
    /// The records carrying a repack of the empty generation `target`, or
    /// `None` when the root has no inline tail to carry it.
    pub(super) fn carried_relocation(
        &self,
        allocation: &worth_store_buffer_pool::OperationAllocationGrant,
        root: &DurablePhysicalRootManifest,
        target: SealedGeneration,
    ) -> Result<Option<CarriedRelocation>, RecordAppendError> {
        let Some(RepackCarrier { input, generation }) =
            self.repack_carrier(allocation, root, target)?
        else {
            return Ok(None);
        };
        Ok(Some(match self.scan_generation(allocation, root, generation)? {
            Some(tail)
                if tail.pages.len() == 1
                    && tail.live_bytes <= super::super::sealed_page_scan::RELOCATION_LIMIT
                    && tail.live.iter().any(|live| live.record == input.record) =>
            {
                CarriedRelocation {
                    relocated: tail.live,
                    vacated: Some((generation, tail.pages, tail.file_bytes)),
                }
            }
            _ => CarriedRelocation {
                relocated: vec![input],
                vacated: None,
            },
        }))
    }

    /// The root's inline tail record with its payload, or `None` when the
    /// root has no tail or the tail lies in `target` itself.
    fn repack_carrier(
        &self,
        allocation: &worth_store_buffer_pool::OperationAllocationGrant,
        root: &DurablePhysicalRootManifest,
        target: SealedGeneration,
    ) -> Result<Option<RepackCarrier>, RecordAppendError> {
        let Some(record) = root.last_inline_record() else {
            return Ok(None);
        };
        let mut discovery = ManifestDiscoveryCounterSnapshot::default();
        let routes = ManifestReader::serving(
            self.residency.clone(),
            self.format,
            self.access,
            root.clone(),
        );
        let Some(CurrentPhysicalRecordPlacement::Inline(placement)) = routes
            .locate(allocation, record, &mut discovery)
            .map_err(|_| damaged())?
        else {
            return Err(damaged());
        };
        let entry = SegmentMembershipReader::serving(
            self.residency.clone(),
            self.format,
            self.access,
            root.clone(),
        )
        .segment_entries(allocation, placement.segment(), &mut discovery)
        .map_err(|_| damaged())?
        .into_iter()
        .find(|entry| entry.page() == placement.page())
        .ok_or_else(damaged)?;
        if placement.segment().get() == target.segment
            && entry.data_generation() == target.generation
        {
            return Ok(None);
        }
        let runtime = self.runtime.upgrade().ok_or(RecordAppendError::Denied(
            RecordAppendDenial::PublicationAuthorityReleased,
        ))?;
        let artifacts = ServingRecordArtifacts::serving(
            runtime.executor.record_serving_media(),
            self.residency.clone(),
        );
        let page = load_selected_page(
            allocation,
            &artifacts,
            self,
            &placement.segment_cell(),
            entry.data_generation(),
            entry.data_page_count(),
            entry.frame_index(),
            u64::from(self.format.declaration().page_size().bytes()),
        )?;
        if page.source_generation != placement.page_generation() {
            return Err(damaged());
        }
        let (range, _) = decode_inline_record(
            &page.source,
            record,
            placement.page_cell(),
            placement.slot_cell(),
        )
        .map_err(|_| damaged())?;
        Ok(Some(RepackCarrier {
            input: MaterializedInlineInput {
                record,
                bytes: page.source.get(range.range()).ok_or_else(damaged)?.to_vec(),
                route_metadata: placement.route_metadata(),
            },
            generation: SealedGeneration {
                segment: placement.segment().get(),
                generation: entry.data_generation(),
            },
        }))
    }
}
