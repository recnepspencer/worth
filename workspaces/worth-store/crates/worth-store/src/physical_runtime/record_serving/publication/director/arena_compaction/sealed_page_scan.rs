//! Finding sealed segment generations worth repacking.
//!
//! A sealed page keeps its file alive while membership names it, however
//! few of its records a route still names. Selection scans one generation
//! file at a time (`generation_scan`) and reports the first whose live bytes
//! fill at most half of it, with that scan and the root it was read under.
//! Foreground commits never scan.

use super::selected_segment_rewrite::damaged;
use std::num::NonZeroU64;

use super::super::RecordPublicationDirector;
use super::sealed_repack_source::SealedRepackSource;
use crate::physical_runtime::record_serving::access::manifest_routing::ManifestDiscoveryCounterSnapshot;
use crate::physical_runtime::record_serving::access::segment_membership::SegmentMembershipReader;
use crate::physical_runtime::record_serving::{RecordAppendDenial, RecordAppendError};
use crate::physical_runtime::SealedGeneration;

mod generation_scan;
pub(in crate::physical_runtime::record_serving) use generation_scan::SealedGenerationScan;
#[cfg(test)]
mod resume_order_tests;

/// Sealed generations one selection call may scan.
const SCAN_LIMIT: usize = 16;

pub(in crate::physical_runtime) enum SealedRepackSelection {
    Candidate(SealedRepackSource),
    ScanExhausted,
    Idle,
}

impl RecordPublicationDirector {
    /// The current root's inline tail generation, used as a pass ceiling so a
    /// repack pass never chases fresh generations it created itself.
    pub(in crate::physical_runtime) fn current_tail_generation(&self) -> Option<SealedGeneration> {
        let (root, _) = self.roots.root_owner.snapshot();
        root.last_inline_segment().map(|tail| SealedGeneration {
            segment: tail.segment_id().get(),
            generation: tail.generation().get(),
        })
    }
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

impl RecordPublicationDirector {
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
        let (root, _) = self.roots.root_owner.snapshot();
        let page_bytes = u64::from(self.roots.format.declaration().page_size().bytes());
        let allocation = self
            .roots
            .residency
            .begin_operation(
                crate::physical_runtime::cache::staging::PhysicalOperationAllocationScope::Maintenance,
                NonZeroU64::new(page_bytes.saturating_mul(4).saturating_add(64 * 1024))
                    .ok_or_else(damaged)?,
            )
            .map_err(|denial| {
                RecordAppendError::Denied(RecordAppendDenial::from_residency(denial))
            })?;
        let membership = SegmentMembershipReader::serving(
            self.roots.residency.clone(),
            self.roots.format,
            self.roots.access,
            root.clone(),
        );
        let start = *self
            .compaction
            .repack_cursor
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
                    .compaction
                    .repack_cursor
                    .lock()
                    .unwrap_or_else(|poisoned| poisoned.into_inner()) = Some(candidate);
                if self.roots.root_owner.pinned_since_birth(
                    crate::physical_runtime::durability::RetiredArtifact::Segment {
                        segment: candidate.segment,
                        generation: candidate.generation,
                    },
                ) {
                    continue;
                }
                if let Some(scan) = self
                    .scan_sealed_generation(&allocation, &root, candidate)?
                    .filter(SealedGenerationScan::worth_repacking)
                {
                    return Ok(SealedRepackSelection::Candidate(SealedRepackSource::read(
                        candidate, &root, scan,
                    )));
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
