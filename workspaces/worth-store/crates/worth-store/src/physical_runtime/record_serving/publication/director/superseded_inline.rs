//! Tail segment generations a root advance left behind.
//!
//! Durable root publication is the retirement record. On reopen the retained
//! root chain reconstructs this work before serving starts. While serving,
//! each published tail step is queued without a capacity drop and examined
//! by a funded, bounded maintenance pass.

use std::collections::VecDeque;
use std::num::NonZeroU64;
use std::sync::Mutex;

use worth_store_buffer_pool::PhysicalOperationAllocationScope;
use worth_store_physical_format::{DurablePhysicalRootManifest, PhysicalSegmentId};

use super::RecordPublicationDirector;
use crate::physical_runtime::record_serving::access::manifest_routing::{
    ManifestDiscoveryCounterSnapshot, ManifestLookupFailure,
};
use crate::physical_runtime::record_serving::access::segment_membership::SegmentMembershipReader;
use crate::physical_runtime::record_serving::admission::displaced_segments::{
    tail_generation_supersession, SegmentDisplacement,
};
use crate::physical_runtime::record_serving::residency::serving_artifacts::ServingRecordArtifacts;
use crate::physical_runtime::{durability::RetiredArtifact, PhysicalRetirementDenial};

#[derive(Debug, Default)]
pub(super) struct SupersededInlineGenerations {
    pending: Mutex<VecDeque<SegmentDisplacement>>,
}

impl SupersededInlineGenerations {
    /// Notes the tail generation `after` superseded, if any. O(1), no I/O.
    pub(super) fn note(
        &self,
        before: &DurablePhysicalRootManifest,
        after: &DurablePhysicalRootManifest,
    ) {
        let Some(step) = tail_generation_supersession(before, after) else {
            return;
        };
        self.push(step);
    }

    fn push(&self, step: SegmentDisplacement) {
        let mut pending = self
            .pending
            .lock()
            .unwrap_or_else(|poisoned| poisoned.into_inner());
        pending.push_back(step);
    }

    fn pop(&self) -> Option<SegmentDisplacement> {
        self.pending
            .lock()
            .unwrap_or_else(|poisoned| poisoned.into_inner())
            .pop_front()
    }

    fn len(&self) -> usize {
        self.pending
            .lock()
            .unwrap_or_else(|poisoned| poisoned.into_inner())
            .len()
    }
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

    /// Verifies one bounded page of pending steps. Failed work moves behind
    /// newer steps and stays reachable from the durable root chain.
    pub(in crate::physical_runtime) fn charge_superseded_inline_generations<Stop>(
        &self,
        limit: usize,
        admit: &mut impl FnMut() -> Result<(), Stop>,
    ) -> Result<(u64, bool, Option<PhysicalRetirementDenial>), Stop> {
        let Some(_owner) = self.try_begin_retirement() else {
            return Ok((0, false, Some(PhysicalRetirementDenial::Waiting)));
        };
        let mut examined = 0u64;
        let mut failure = None;
        for _ in 0..limit.min(self.superseded_inline.len()) {
            admit()?;
            let Some(step) = self.superseded_inline.pop() else {
                break;
            };
            examined = examined.saturating_add(1);
            if let Err(denial) = self.charge_superseded_step(step) {
                self.superseded_inline.push(step);
                failure.get_or_insert(denial);
            }
        }
        Ok((examined, self.superseded_inline.len() != 0, failure))
    }

    fn charge_superseded_step(
        &self,
        step: SegmentDisplacement,
    ) -> Result<(), PhysicalRetirementDenial> {
        use PhysicalRetirementDenial as Denial;
        let root = self.root_owner.published_root();
        if root.last_inline_segment().is_some_and(|tail| {
            tail.segment_id().get() == step.segment_id && tail.generation().get() == step.generation
        }) {
            return Ok(());
        }
        let segment = PhysicalSegmentId::from_raw(step.segment_id)
            .map_err(|_| Denial::SupersededMembership)?;
        let page = u64::from(self.format.declaration().page_size().bytes());
        let allocation = self
            .residency
            .begin_operation(
                PhysicalOperationAllocationScope::Maintenance,
                NonZeroU64::new(page).expect("the admitted format has a positive page size"),
            )
            .map_err(Denial::SupersededResidency)?;
        let mut discovery = ManifestDiscoveryCounterSnapshot::default();
        let entries = SegmentMembershipReader::serving(
            self.residency.clone(),
            self.format,
            self.access,
            root,
        )
        .segment_entries(&allocation, segment, &mut discovery)
        .map_err(|failure| match failure {
            ManifestLookupFailure::Residency(cause) => Denial::SupersededResidency(cause),
            ManifestLookupFailure::Backend(cause) => Denial::SupersededArtifact(cause),
            _ => Denial::SupersededMembership,
        })?;
        if entries
            .iter()
            .any(|entry| entry.data_generation() == step.generation)
        {
            return Ok(());
        }
        let runtime = self.runtime.upgrade().ok_or(Denial::Unresolved)?;
        let artifact = RetiredArtifact::Segment {
            segment: step.segment_id,
            generation: step.generation,
        };
        let artifacts = ServingRecordArtifacts::serving(
            runtime.executor.record_serving_media(),
            self.residency.clone(),
        );
        if let Some(bytes) = artifacts
            .retained_bytes(artifact)
            .map_err(Denial::SupersededArtifact)?
        {
            self.root_owner
                .restore_displaced(step.source_root, artifact, bytes);
        }
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::{SegmentDisplacement, SupersededInlineGenerations};

    #[test]
    fn supersession_admission_keeps_generations_beyond_the_former_ring_capacity() {
        let pending = SupersededInlineGenerations::default();
        for generation in 1..=4_200 {
            pending.push(SegmentDisplacement {
                source_root: generation,
                segment_id: 1,
                generation,
            });
        }
        for generation in 1..=4_200 {
            assert_eq!(pending.pop().unwrap().generation, generation);
        }
        assert!(pending.pop().is_none());
    }
}
