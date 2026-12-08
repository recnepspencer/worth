//! Reading one sealed segment generation file under one root: the pages
//! membership names, each record its route still names at exactly that slot,
//! and the newest page LSN those pages carry.
//!
//! The scan is a pure function of the root and the generation file, which is
//! written once: selection reads it, and preparation and planning reuse it
//! under that same root (`SealedRepackSource`). Cost: one membership path for
//! the segment, then one page load and one route descent per record on each
//! named page.

use super::super::selected_segment_rewrite::damaged;
use worth_store_physical_format::{
    decode_data_frame_page_lsn, decode_inline_record, CurrentPhysicalRecordPlacement,
    DurableFrameKind, DurablePhysicalRootManifest, PhysicalGenerationAuthority, PhysicalSegmentId,
    SegmentPageKey,
};

use super::super::super::RecordPublicationDirector;
use super::super::rewrite_pages::load_selected_page;
use crate::physical_runtime::record_serving::access::manifest_routing::{
    ManifestDiscoveryCounterSnapshot, ManifestReader,
};
use crate::physical_runtime::record_serving::access::segment_membership::SegmentMembershipReader;
use crate::physical_runtime::record_serving::frames::serving_artifacts::ServingRecordArtifacts;
use crate::physical_runtime::record_serving::planning::batch_placement::MaterializedInlineInput;
use crate::physical_runtime::record_serving::{RecordAppendDenial, RecordAppendError};
use crate::physical_runtime::SealedGeneration;

/// One sealed generation file under the root it was read from.
pub(in crate::physical_runtime::record_serving) struct SealedGenerationScan {
    /// Every page of the file the root's membership names, ascending.
    pub(in crate::physical_runtime::record_serving) pages: Vec<SegmentPageKey>,
    /// Each record a route still names on those pages, in page and slot order.
    pub(in crate::physical_runtime::record_serving) live: Vec<MaterializedInlineInput>,
    pub(in crate::physical_runtime::record_serving) live_bytes: u64,
    pub(in crate::physical_runtime::record_serving) file_bytes: u64,
    /// The newest page LSN of those pages: the WAL member that wrote the file.
    pub(in crate::physical_runtime::record_serving) newest_page_lsn: u64,
}

impl RecordPublicationDirector {
    /// Reads `target` under `root`. `None` when the root's membership no longer
    /// names it or it holds the root's inline tail, which only appends copy.
    pub(in crate::physical_runtime::record_serving) fn scan_sealed_generation(
        &self,
        allocation: &crate::physical_runtime::cache::staging::OperationAllocationGrant,
        root: &DurablePhysicalRootManifest,
        target: SealedGeneration,
    ) -> Result<Option<SealedGenerationScan>, RecordAppendError> {
        if root.last_inline_segment().is_some_and(|tail| {
            tail.segment_id().get() == target.segment
                && tail.generation().get() == target.generation
        }) {
            return Ok(None);
        }
        let segment = PhysicalSegmentId::from_raw(target.segment).map_err(|_| damaged())?;
        let mut discovery = ManifestDiscoveryCounterSnapshot::default();
        let mut named = SegmentMembershipReader::serving(
            self.roots.residency.clone(),
            self.roots.format,
            self.roots.access,
            root.clone(),
        )
        .segment_entries(allocation, segment, &mut discovery)
        .map_err(|_| damaged())?;
        named.retain(|entry| entry.data_generation() == target.generation);
        let Some(first) = named.first() else {
            return Ok(None);
        };
        let page_bytes = u64::from(self.roots.format.declaration().page_size().bytes());
        let runtime = self
            .roots
            .runtime
            .upgrade()
            .ok_or(RecordAppendError::Denied(
                RecordAppendDenial::PublicationAuthorityReleased,
            ))?;
        let artifacts = ServingRecordArtifacts::serving(
            runtime.executor.record_serving_media(),
            self.roots.residency.clone(),
        );
        let routes = ManifestReader::serving(
            self.roots.residency.clone(),
            self.roots.format,
            self.roots.access,
            root.clone(),
        );
        let file = PhysicalGenerationAuthority::for_canonical_physical_format()
            .segment_cell(segment)
            .with_segment_generation(
                worth_store_physical_format::PhysicalGeneration::from_raw(target.generation)
                    .map_err(|_| damaged())?,
            );
        let mut scan = SealedGenerationScan {
            pages: Vec::with_capacity(named.len()),
            live: Vec::new(),
            live_bytes: 0,
            file_bytes: u64::from(first.data_page_count()) * page_bytes,
            newest_page_lsn: 0,
        };
        for entry in &named {
            if entry.data_page_count() != first.data_page_count() {
                return Err(damaged());
            }
            scan.pages.push(SegmentPageKey::from(*entry));
            let page = load_selected_page(
                allocation,
                &artifacts,
                self,
                &file,
                target.generation,
                entry.data_page_count(),
                entry.frame_index(),
                page_bytes,
            )?;
            let page_lsn = decode_data_frame_page_lsn(&page.source, DurableFrameKind::InlinePage)
                .map_err(|_| damaged())?;
            scan.newest_page_lsn = scan.newest_page_lsn.max(page_lsn.get());
            for record in &page.records {
                let route = routes
                    .locate(allocation, record.record, &mut discovery)
                    .map_err(|_| damaged())?;
                let Some(CurrentPhysicalRecordPlacement::Inline(placement)) = route else {
                    continue;
                };
                if placement.segment() != segment
                    || placement.page() != entry.page()
                    || placement.page_generation() != page.source_generation
                    || placement.slot() != record.slot
                    || placement.slot_generation() != record.slot_generation
                {
                    continue;
                }
                let (range, _) = decode_inline_record(
                    &page.source,
                    record.record,
                    placement.page_cell(),
                    placement.slot_cell(),
                )
                .map_err(|_| damaged())?;
                let bytes = page.source.get(range.range()).ok_or_else(damaged)?.to_vec();
                scan.live_bytes = scan.live_bytes.saturating_add(bytes.len() as u64);
                scan.live.push(MaterializedInlineInput {
                    record: record.record,
                    bytes,
                    route_metadata: placement.route_metadata(),
                });
            }
        }
        Ok(Some(scan))
    }
}
