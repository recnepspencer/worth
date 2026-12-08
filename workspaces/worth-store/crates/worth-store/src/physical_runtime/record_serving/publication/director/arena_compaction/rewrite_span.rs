use super::selected_segment_rewrite::damaged;
use std::{collections::BTreeSet, num::NonZeroU64, ops::Range};

use sha2::{Digest, Sha256};

use super::super::RecordPublicationDirector;
use crate::physical_runtime::record_serving::planning::published_segment_reuse::{
    load_published_segment, ReusableSegmentContext,
};
use crate::physical_runtime::record_serving::planning::reusable_inline_tail::last_inline_placement;
use crate::physical_runtime::record_serving::{RecordAppendDenial, RecordAppendError};

use worth_store_physical_format::{
    DurablePhysicalRootManifest, PhysicalSegmentId, RecordSegmentPageManifestEntry,
};

use crate::physical_runtime::record_serving::access::manifest_routing::ManifestDiscoveryCounterSnapshot;
use crate::physical_runtime::record_serving::access::segment_membership::SegmentMembershipReader;
use crate::physical_runtime::record_serving::planning::inline_plan_failure::manifest_lookup_failure;

/// What the current root still reads from a rewrite's source generation.
///
/// Append generations are compact and a sparse span rewrite leaves holes, so
/// neither frame position nor file length says which frames are live. Only
/// the current membership entries that name the generation do.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(in super::super) enum RewriteSpanLiveness {
    /// Every frame in the span is live and the root reads other frames of the
    /// generation too; the file must stay after the rewrite.
    LiveWithRetainedFrames,
    /// The span covers every live frame, so the rewrite leaves the generation
    /// unreachable from the resulting root.
    LiveAndDisplacesSource,
    /// Some frame in the span is not a live frame of this generation.
    NotLive,
}

impl RewriteSpanLiveness {
    pub(in super::super) fn classify(
        entries: &[RecordSegmentPageManifestEntry],
        generation: u64,
        span: Range<u32>,
    ) -> Self {
        let live = entries
            .iter()
            .filter(|entry| entry.data_generation() == generation)
            .map(|entry| entry.frame_index())
            .collect::<BTreeSet<_>>();
        if span.is_empty() || !span.clone().all(|frame| live.contains(&frame)) {
            return Self::NotLive;
        }
        if live.iter().all(|frame| span.contains(frame)) {
            Self::LiveAndDisplacesSource
        } else {
            Self::LiveWithRetainedFrames
        }
    }

    /// Admits the span or reports the typed denial before any effect.
    pub(in super::super) fn displaces_source(self) -> Result<bool, RecordAppendError> {
        match self {
            Self::LiveWithRetainedFrames => Ok(false),
            Self::LiveAndDisplacesSource => Ok(true),
            Self::NotLive => Err(RecordAppendError::Denied(
                RecordAppendDenial::RewriteSpanNotLive,
            )),
        }
    }
}

impl RecordPublicationDirector {
    /// Classifies the rewrite span against the root's membership of `segment`.
    ///
    /// Reads only the membership blocks that hold `segment`.
    pub(in super::super) fn rewrite_source_liveness(
        &self,
        allocation: &crate::physical_runtime::cache::staging::OperationAllocationGrant,
        root: &DurablePhysicalRootManifest,
        segment: PhysicalSegmentId,
        generation: u64,
        span: Range<u32>,
    ) -> Result<RewriteSpanLiveness, RecordAppendError> {
        let mut discovery = ManifestDiscoveryCounterSnapshot::default();
        let entries = SegmentMembershipReader::serving(
            self.roots.residency.clone(),
            self.roots.format,
            self.roots.access,
            root.clone(),
        )
        .segment_entries(allocation, segment, &mut discovery)
        .map_err(manifest_lookup_failure)?;
        Ok(RewriteSpanLiveness::classify(&entries, generation, span))
    }
}

pub(in super::super) fn rewrite_basis_digest(
    record: worth_store_physical_format::PersistedRecordIdentity,
    pages: u32,
    span_start: u32,
) -> [u8; 32] {
    let mut digest = Sha256::new();
    digest.update(b"store.physical.rewrite-basis.v3");
    digest.update(record.allocation_epoch());
    digest.update(record.ordinal().to_le_bytes());
    digest.update(pages.to_le_bytes());
    digest.update(span_start.to_le_bytes());
    digest.finalize().into()
}

impl RecordPublicationDirector {
    pub(in super::super) fn selected_rewrite_span_start(
        &self,
        placement: crate::physical_runtime::AdmittedRecordPlacementPolicy,
        pages: u32,
    ) -> Result<u32, RecordAppendError> {
        let page_bytes = u64::from(self.roots.format.declaration().page_size().bytes());
        let allocation = self
            .roots
            .residency
            .begin_foreground_write_operation(
                NonZeroU64::new(page_bytes * u64::from(pages)).ok_or_else(damaged)?,
            )
            .map_err(|denial| {
                RecordAppendError::Denied(RecordAppendDenial::from_residency(denial))
            })?;
        let (current_root, current_free_space) = self.roots.root_owner.snapshot();
        let last = last_inline_placement(
            &allocation,
            self.roots.residency.clone(),
            self.roots.format,
            self.roots.access,
            &current_root,
            placement,
        )?
        .ok_or_else(damaged)?;
        let (segment, _) = load_published_segment(
            ReusableSegmentContext {
                allocation: &allocation,
                residency: self.roots.residency.clone(),
                format: self.roots.format,
                access: self.roots.access,
                current_root: &current_root,
                current_free_space: &current_free_space,
                placement,
            },
            Some(last),
        )?;
        let segment = segment.ok_or_else(damaged)?;
        let page_entry = segment.last_published_page.ok_or_else(damaged)?;
        let tail_bound = page_entry
            .frame_index()
            .checked_add(1)
            .ok_or_else(damaged)?;
        let start = tail_bound.checked_sub(pages).ok_or_else(span_not_live)?;
        self.rewrite_source_liveness(
            &allocation,
            &current_root,
            segment.segment.segment_id(),
            page_entry.data_generation(),
            start..tail_bound,
        )?
        .displaces_source()?;
        Ok(start)
    }
}

pub(super) fn span_not_live() -> RecordAppendError {
    RecordAppendError::Denied(RecordAppendDenial::RewriteSpanNotLive)
}
