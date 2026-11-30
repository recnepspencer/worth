//! Tail segment generations a root advance left behind.
//!
//! An append to the tail page, like a rewrite, copies that page into the
//! segment's next generation. Once the current root reads no frame from the
//! predecessor generation its file is garbage that no rewrite charged. Each
//! root advance notes the step in O(1) with no I/O; the bounded reclaim pass
//! verifies it against the current root's membership and charges the file as
//! displaced, so foreground commits never pay for it. A note the bounded queue
//! drops is not lost: reopen rediscovers the same step from the root chain.

use std::collections::VecDeque;
use std::num::NonZeroU64;
use std::sync::Mutex;

use worth_store_buffer_pool::PhysicalOperationAllocationScope;
use worth_store_physical_format::{DurablePhysicalRootManifest, PhysicalSegmentId};

use super::RecordPublicationDirector;
use crate::physical_runtime::durability::RetiredArtifact;
use crate::physical_runtime::record_serving::access::manifest_routing::ManifestDiscoveryCounterSnapshot;
use crate::physical_runtime::record_serving::access::segment_membership::SegmentMembershipReader;
use crate::physical_runtime::record_serving::admission::displaced_segments::{
    tail_generation_supersession, SegmentDisplacement,
};
use crate::physical_runtime::record_serving::residency::serving_artifacts::ServingRecordArtifacts;

/// The most unverified steps kept between reclaim passes.
const PENDING_LIMIT: usize = 4096;

#[derive(Debug, Default)]
pub(super) struct SupersededInlineGenerations {
    pending: Mutex<VecDeque<SegmentDisplacement>>,
    /// The sealed generation the last repack selection considered.
    repack_cursor: Mutex<Option<crate::physical_runtime::SealedGeneration>>,
}

impl SupersededInlineGenerations {
    pub(super) fn repack_cursor(&self) -> Option<crate::physical_runtime::SealedGeneration> {
        *self
            .repack_cursor
            .lock()
            .unwrap_or_else(|poisoned| poisoned.into_inner())
    }

    pub(super) fn set_repack_cursor(&self, cursor: crate::physical_runtime::SealedGeneration) {
        *self
            .repack_cursor
            .lock()
            .unwrap_or_else(|poisoned| poisoned.into_inner()) = Some(cursor);
    }

    /// Notes the tail generation `after` superseded, if any. O(1), no I/O.
    pub(super) fn note(
        &self,
        before: &DurablePhysicalRootManifest,
        after: &DurablePhysicalRootManifest,
    ) {
        let Some(step) = tail_generation_supersession(before, after) else {
            return;
        };
        self.push_bounded(step);
    }

    fn push_bounded(&self, step: SegmentDisplacement) {
        let mut pending = self
            .pending
            .lock()
            .unwrap_or_else(|poisoned| poisoned.into_inner());
        while pending.len() >= PENDING_LIMIT {
            pending.pop_front();
        }
        pending.push_back(step);
    }

    fn pop(&self) -> Option<SegmentDisplacement> {
        self.pending
            .lock()
            .unwrap_or_else(|poisoned| poisoned.into_inner())
            .pop_front()
    }

    fn restore(&self, step: SegmentDisplacement) {
        let mut pending = self
            .pending
            .lock()
            .unwrap_or_else(|poisoned| poisoned.into_inner());
        if pending.len() < PENDING_LIMIT {
            pending.push_front(step);
        }
    }
}

/// What one noted step turned out to be against the current root.
enum StepFate {
    /// The current root still reads the generation, or its file is gone.
    Live,
    /// Charged as a displaced artifact for retirement.
    Charged,
    /// Membership or the file could not be read; retried by a later pass.
    Deferred,
}

impl RecordPublicationDirector {
    /// Seeds artifact births from the roots reopen loaded.
    pub(in crate::physical_runtime) fn seed_artifact_births(
        &self,
        roots: &[DurablePhysicalRootManifest],
    ) {
        self.root_owner.seed_artifact_births(roots);
    }

    pub(super) fn note_superseded_inline_generation(
        &self,
        before: &DurablePhysicalRootManifest,
        after: &DurablePhysicalRootManifest,
    ) {
        self.superseded_inline.note(before, after);
    }

    /// Verifies at most `limit` noted steps and charges each generation the
    /// current root no longer reads. Serialized with retirement ownership so a
    /// concurrent retirement cannot remove and complete a segment between stat
    /// and charging, and funded per step through `admit`.
    pub(in crate::physical_runtime) fn charge_superseded_inline_generations<Stop>(
        &self,
        limit: usize,
        admit: &mut impl FnMut() -> Result<(), Stop>,
    ) -> Result<usize, Stop> {
        let Some(_owner) = self.try_begin_retirement() else {
            return Ok(0);
        };
        let mut charged = 0;
        for _ in 0..limit {
            let Some(step) = self.superseded_inline.pop() else {
                break;
            };
            if let Err(stop) = admit() {
                self.superseded_inline.restore(step);
                return Err(stop);
            }
            match self.superseded_step_fate(step) {
                StepFate::Live => {}
                StepFate::Charged => charged += 1,
                StepFate::Deferred => {
                    self.superseded_inline.restore(step);
                    break;
                }
            }
        }
        Ok(charged)
    }

    fn superseded_step_fate(&self, step: SegmentDisplacement) -> StepFate {
        let (root, _) = self.root_owner.snapshot();
        if root.last_inline_segment().is_some_and(|tail| {
            tail.segment_id().get() == step.segment_id && tail.generation().get() == step.generation
        }) {
            return StepFate::Live;
        }
        let Ok(segment) = PhysicalSegmentId::from_raw(step.segment_id) else {
            return StepFate::Live;
        };
        let Ok(allocation) = self.residency.begin_operation(
            PhysicalOperationAllocationScope::Maintenance,
            NonZeroU64::new(64 * 1024).expect("membership read grant is nonzero"),
        ) else {
            return StepFate::Deferred;
        };
        let mut discovery = ManifestDiscoveryCounterSnapshot::default();
        let Ok(entries) = SegmentMembershipReader::serving(
            self.residency.clone(),
            self.format,
            self.access,
            root,
        )
        .segment_entries(&allocation, segment, &mut discovery) else {
            return StepFate::Deferred;
        };
        if entries
            .iter()
            .any(|entry| entry.data_generation() == step.generation)
        {
            return StepFate::Live;
        }
        let Some(runtime) = self.runtime.upgrade() else {
            return StepFate::Deferred;
        };
        let artifact = RetiredArtifact::Segment {
            segment: step.segment_id,
            generation: step.generation,
        };
        let artifacts = ServingRecordArtifacts::serving(
            runtime.executor.record_serving_media(),
            self.residency.clone(),
        );
        let page = u64::from(self.format.declaration().page_size().bytes());
        match artifacts.retained_bytes(artifact) {
            // A multi-page generation keeps sealed pages past the tail copy;
            // the step that removes its last page charges it (and reopen
            // rediscovers that charge), never this tail step.
            Ok(Some(bytes)) if bytes != page => StepFate::Live,
            Ok(Some(bytes)) => {
                self.root_owner
                    .restore_displaced(step.source_root, artifact, bytes);
                StepFate::Charged
            }
            Ok(None) => StepFate::Live,
            Err(_) => StepFate::Deferred,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::{SegmentDisplacement, SupersededInlineGenerations, PENDING_LIMIT};

    #[test]
    fn pending_queue_stays_bounded_across_restore_and_push() {
        let queue = SupersededInlineGenerations::default();
        for generation in 1..=(PENDING_LIMIT as u64) {
            queue.push_bounded(SegmentDisplacement {
                source_root: generation,
                segment_id: 1,
                generation,
            });
        }
        let popped = queue.pop().expect("queue is full");
        queue.push_bounded(SegmentDisplacement {
            source_root: PENDING_LIMIT as u64 + 1,
            segment_id: 1,
            generation: PENDING_LIMIT as u64 + 1,
        });
        queue.restore(popped);
        for extra in 2..=16u64 {
            queue.push_bounded(SegmentDisplacement {
                source_root: PENDING_LIMIT as u64 + extra,
                segment_id: 1,
                generation: PENDING_LIMIT as u64 + extra,
            });
        }
        assert_eq!(queue.pending.lock().unwrap().len(), PENDING_LIMIT);
    }
}
