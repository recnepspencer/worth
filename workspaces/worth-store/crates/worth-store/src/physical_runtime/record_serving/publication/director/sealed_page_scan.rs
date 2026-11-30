//! Finding sealed segment generations worth repacking, and reading what a
//! repack of one must move.
//!
//! A sealed page keeps its file alive for as long as membership names it,
//! however few of its records any route still names: anchored replacements
//! release whole member sets, so pages empty out from the inside. A scan reads
//! one sealed generation file's pages, keeps each record its route still
//! names at exactly that slot, and reports the file sparse when those live
//! bytes fill at most half of it. Foreground commits never scan.

use std::num::NonZeroU64;

use worth_store_physical_format::{
    decode_inline_record, CurrentPhysicalRecordPlacement, DurablePhysicalRootManifest,
    PhysicalGenerationAuthority, PhysicalSegmentId, SegmentPageKey,
};

use super::rewrite_pages::load_selected_page;
use super::RecordPublicationDirector;
use crate::physical_runtime::record_serving::access::manifest_routing::{
    ManifestDiscoveryCounterSnapshot, ManifestReader,
};
use crate::physical_runtime::record_serving::access::segment_membership::SegmentMembershipReader;
use crate::physical_runtime::record_serving::planning::batch_placement::MaterializedInlineInput;
use crate::physical_runtime::record_serving::residency::serving_artifacts::ServingRecordArtifacts;
use crate::physical_runtime::record_serving::{RecordAppendDenial, RecordAppendError};
use crate::physical_runtime::SealedGeneration;

/// The most live bytes one repack relocates (the rewrite span ceiling).
pub(super) const RELOCATION_LIMIT: u64 = 192 * 1024;
/// Sealed generations one selection call may scan.
const SCAN_LIMIT: usize = 16;

/// One sealed generation file under the root it was read from.
pub(super) struct SealedGenerationScan {
    /// Every page of the file the root's membership names, ascending.
    pub(super) pages: Vec<SegmentPageKey>,
    /// Each record a route still names on those pages, in page and slot order.
    pub(super) live: Vec<MaterializedInlineInput>,
    pub(super) live_bytes: u64,
    pub(super) file_bytes: u64,
}

impl SealedGenerationScan {
    /// At most half the file is live and its live bytes fit one repack.
    fn worth_repacking(&self) -> bool {
        self.live_bytes.saturating_mul(2) <= self.file_bytes && self.live_bytes <= RELOCATION_LIMIT
    }
}

fn damaged() -> RecordAppendError {
    RecordAppendError::Denied(RecordAppendDenial::PublishedLayoutDamaged)
}

impl RecordPublicationDirector {
    /// Reads `target` under `root`. `None` when the root's membership no longer
    /// names it or it holds the root's inline tail, which only appends copy.
    pub(super) fn scan_sealed_generation(
        &self,
        allocation: &worth_store_buffer_pool::OperationAllocationGrant,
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
            self.residency.clone(),
            self.format,
            self.access,
            root.clone(),
        )
        .segment_entries(allocation, segment, &mut discovery)
        .map_err(|_| damaged())?;
        named.retain(|entry| entry.data_generation() == target.generation);
        let Some(first) = named.first() else {
            return Ok(None);
        };
        let page_bytes = u64::from(self.format.declaration().page_size().bytes());
        let file_bytes = u64::from(first.data_page_count()) * page_bytes;
        let runtime = self.runtime.upgrade().ok_or(RecordAppendError::Denied(
            RecordAppendDenial::PublicationAuthorityReleased,
        ))?;
        let artifacts = ServingRecordArtifacts::serving(
            runtime.executor.record_serving_media(),
            self.residency.clone(),
        );
        let routes = ManifestReader::serving(
            self.residency.clone(),
            self.format,
            self.access,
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
            file_bytes,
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

    /// The next sealed generation worth repacking under the current root,
    /// resuming after the last one considered. Scans at most `SCAN_LIMIT`.
    pub(in crate::physical_runtime) fn next_sealed_page_repack(
        &self,
    ) -> Result<Option<SealedGeneration>, RecordAppendError> {
        let (root, _) = self.root_owner.snapshot();
        let Some(tail) = root.last_inline_segment() else {
            return Ok(None);
        };
        let page_bytes = u64::from(self.format.declaration().page_size().bytes());
        let allocation = self
            .residency
            .begin_operation(
                worth_store_buffer_pool::PhysicalOperationAllocationScope::Maintenance,
                NonZeroU64::new(page_bytes.saturating_mul(4).saturating_add(64 * 1024))
                    .ok_or_else(damaged)?,
            )
            .map_err(|denial| {
                RecordAppendError::Denied(RecordAppendDenial::from_residency(denial))
            })?;
        let membership = SegmentMembershipReader::serving(
            self.residency.clone(),
            self.format,
            self.access,
            root.clone(),
        );
        let mut candidates = std::collections::BTreeSet::new();
        for segment in 1..=tail.segment_id().get() {
            let mut discovery = ManifestDiscoveryCounterSnapshot::default();
            let id = PhysicalSegmentId::from_raw(segment).map_err(|_| damaged())?;
            let entries = membership
                .segment_entries(&allocation, id, &mut discovery)
                .map_err(|_| damaged())?;
            candidates.extend(entries.iter().map(|entry| SealedGeneration {
                segment,
                generation: entry.data_generation(),
            }));
        }
        // Resume after the last candidate considered, wrapping around.
        let after = self.superseded_inline.repack_cursor();
        let (later, earlier): (Vec<_>, Vec<_>) = candidates
            .into_iter()
            .partition(|candidate| after.is_none_or(|after| *candidate > after));
        for candidate in later.into_iter().chain(earlier).take(SCAN_LIMIT) {
            self.superseded_inline.set_repack_cursor(candidate);
            if self
                .scan_sealed_generation(&allocation, &root, candidate)?
                .is_some_and(|scan| scan.worth_repacking())
            {
                return Ok(Some(candidate));
            }
        }
        Ok(None)
    }
}
