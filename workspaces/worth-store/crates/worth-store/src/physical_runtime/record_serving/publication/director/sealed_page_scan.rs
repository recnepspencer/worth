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

/// Sealed generations one selection call may scan.
const SCAN_LIMIT: usize = 16;

pub(in crate::physical_runtime) enum SealedRepackSelection {
    Candidate(SealedGeneration),
    ScanExhausted,
    Idle,
}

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
    /// At most half of the generation file holds routed payload.
    fn worth_repacking(&self) -> bool {
        sealed_payload_is_sparse(self.live_bytes, self.file_bytes)
    }
}

fn sealed_payload_is_sparse(live_bytes: u64, file_bytes: u64) -> bool {
    live_bytes <= file_bytes / 2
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
        self.scan_generation(allocation, root, target)
    }

    /// Reads `target` under `root`, the inline tail's generation included.
    pub(super) fn scan_generation(
        &self,
        allocation: &worth_store_buffer_pool::OperationAllocationGrant,
        root: &DurablePhysicalRootManifest,
        target: SealedGeneration,
    ) -> Result<Option<SealedGenerationScan>, RecordAppendError> {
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

    /// The current root's inline tail generation, used as a pass ceiling so a
    /// repack pass never chases fresh generations it created itself.
    pub(in crate::physical_runtime) fn current_tail_generation(&self) -> Option<SealedGeneration> {
        let (root, _) = self.root_owner.snapshot();
        root.last_inline_segment().map(|tail| SealedGeneration {
            segment: tail.segment_id().get(),
            generation: tail.generation().get(),
        })
    }

    /// The next sealed generation worth repacking under the current root,
    /// resuming after the last one considered and wrapping around once. At
    /// most `SCAN_LIMIT` generations are examined, each segment found by one
    /// membership path from the cursor. Any generation newer than `ceiling`
    /// (created by this repack pass itself) is skipped so the cursor wraps
    /// around to older generations instead of chasing its own output. A
    /// generation a durable pin has held since its birth is skipped (repacking
    /// it would only duplicate it while the pin keeps the original).
    pub(in crate::physical_runtime) fn next_sealed_page_repack(
        &self,
        ceiling: Option<SealedGeneration>,
    ) -> Result<SealedRepackSelection, RecordAppendError> {
        let (root, _) = self.root_owner.snapshot();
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
        let start = *self
            .sealed_repack_cursor
            .lock()
            .unwrap_or_else(|poisoned| poisoned.into_inner());
        let mut order = ResumeOrder::after(start);
        let mut minimum = start.map_or(1, |cursor| cursor.segment);
        let mut examined = 0;
        loop {
            let mut discovery = ManifestDiscoveryCounterSnapshot::default();
            let Some(segment) = membership
                .first_segment_from(&allocation, minimum, &mut discovery)
                .map_err(|_| damaged())?
            else {
                if !order.wrap() {
                    return Ok(SealedRepackSelection::Idle);
                }
                minimum = 1;
                continue;
            };
            let mut generations = membership
                .segment_entries(&allocation, segment, &mut discovery)
                .map_err(|_| damaged())?
                .iter()
                .map(|entry| entry.data_generation())
                .collect::<Vec<_>>();
            generations.sort_unstable();
            generations.dedup();
            for generation in generations {
                let candidate = SealedGeneration {
                    segment: segment.get(),
                    generation,
                };
                if ceiling.is_some_and(|limit| candidate > limit) {
                    continue;
                }
                match order.admit(candidate) {
                    Admission::Skip => continue,
                    Admission::Done => return Ok(SealedRepackSelection::Idle),
                    Admission::Consider => {}
                }
                if examined == SCAN_LIMIT {
                    return Ok(SealedRepackSelection::ScanExhausted);
                }
                examined += 1;
                *self
                    .sealed_repack_cursor
                    .lock()
                    .unwrap_or_else(|poisoned| poisoned.into_inner()) = Some(candidate);
                if self.root_owner.pinned_since_birth(
                    crate::physical_runtime::durability::RetiredArtifact::Segment {
                        segment: candidate.segment,
                        generation: candidate.generation,
                    },
                ) {
                    continue;
                }
                if self
                    .scan_sealed_generation(&allocation, &root, candidate)?
                    .is_some_and(|scan| scan.worth_repacking())
                {
                    return Ok(SealedRepackSelection::Candidate(candidate));
                }
            }
            minimum = segment.get().checked_add(1).ok_or_else(damaged)?;
        }
    }
}

/// Where a candidate falls in one wrap-around pass that resumes after a
/// cursor: first every candidate above it, then from the start through it.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Admission {
    Consider,
    Skip,
    Done,
}

#[derive(Debug, Clone, Copy)]
struct ResumeOrder {
    after: Option<SealedGeneration>,
    wrapped: bool,
}

impl ResumeOrder {
    const fn after(after: Option<SealedGeneration>) -> Self {
        Self {
            after,
            wrapped: after.is_none(),
        }
    }

    /// Restarts from the lowest candidate; `false` once already wrapped.
    fn wrap(&mut self) -> bool {
        !std::mem::replace(&mut self.wrapped, true)
    }

    fn admit(&self, candidate: SealedGeneration) -> Admission {
        match (self.after, self.wrapped) {
            (None, _) => Admission::Consider,
            (Some(after), false) if candidate <= after => Admission::Skip,
            (Some(after), true) if candidate > after => Admission::Done,
            _ => Admission::Consider,
        }
    }
}

#[cfg(test)]
mod resume_order_tests {
    use super::{sealed_payload_is_sparse, Admission, ResumeOrder, SealedGeneration};

    fn generation(segment: u64, generation: u64) -> SealedGeneration {
        SealedGeneration {
            segment,
            generation,
        }
    }

    /// Replays one pass over `candidates` (ascending, as membership yields
    /// them), wrapping at the end once.
    fn pass(
        after: Option<SealedGeneration>,
        candidates: &[SealedGeneration],
    ) -> Vec<SealedGeneration> {
        let mut order = ResumeOrder::after(after);
        let mut visited = Vec::new();
        loop {
            for candidate in candidates {
                match order.admit(*candidate) {
                    Admission::Skip => {}
                    Admission::Consider => visited.push(*candidate),
                    Admission::Done => return visited,
                }
            }
            if !order.wrap() {
                return visited;
            }
        }
    }

    #[test]
    fn sparse_generations_are_eligible_at_every_page_boundary() {
        for file_bytes in (16 * 1024..=512 * 1024).step_by(16 * 1024) {
            let half = file_bytes / 2;
            assert!(sealed_payload_is_sparse(0, file_bytes));
            assert!(sealed_payload_is_sparse(half, file_bytes), "{file_bytes}");
            assert!(
                !sealed_payload_is_sparse(half + 1, file_bytes),
                "{file_bytes}"
            );
        }
    }

    #[test]
    fn a_pass_resumes_after_the_cursor_and_visits_every_candidate_once() {
        let all = [
            generation(1, 1),
            generation(1, 3),
            generation(2, 2),
            generation(4, 1),
        ];
        assert_eq!(pass(None, &all), all.to_vec());
        assert_eq!(
            pass(Some(generation(1, 3)), &all),
            vec![
                generation(2, 2),
                generation(4, 1),
                generation(1, 1),
                generation(1, 3)
            ]
        );
        // A cursor whose generation has since left membership still resumes.
        assert_eq!(
            pass(Some(generation(3, 9)), &all),
            vec![
                generation(4, 1),
                generation(1, 1),
                generation(1, 3),
                generation(2, 2)
            ]
        );
    }
}
