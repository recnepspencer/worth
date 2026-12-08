//! Tail segment generations a root advance left behind.
//!
//! Durable root publication is the retirement record. On reopen the retained
//! root chain reconstructs this work before serving starts. While serving,
//! each published tail step is queued without a capacity drop and examined
//! by a funded, bounded maintenance pass.

use std::collections::VecDeque;
use std::num::NonZeroU64;
use std::sync::MutexGuard;

use crate::physical_runtime::cache::staging::PhysicalOperationAllocationScope;
use worth_store_physical_format::{DurablePhysicalRootManifest, PhysicalSegmentId};

use super::{super::RecordPublicationDirector, ArenaCompactionOwner};
use crate::physical_runtime::record_serving::access::manifest_routing::{
    ManifestDiscoveryCounterSnapshot, ManifestLookupFailure,
};
use crate::physical_runtime::record_serving::access::segment_membership::SegmentMembershipReader;
use crate::physical_runtime::record_serving::admission::displaced_segments::{
    tail_generation_supersession, SegmentDisplacement,
};
use crate::physical_runtime::record_serving::frames::serving_artifacts::ServingRecordArtifacts;
use crate::physical_runtime::{durability::RetiredArtifact, PhysicalRetirementDenial};

impl ArenaCompactionOwner {
    /// Notes a superseded inline tail generation in O(1), without I/O.
    pub(in super::super) fn note_superseded_inline_generation(
        &self,
        before: &DurablePhysicalRootManifest,
        after: &DurablePhysicalRootManifest,
    ) {
        if let Some(step) = tail_generation_supersession(before, after) {
            self.lock_superseded_inline().push_back(step);
        }
    }

    fn lock_superseded_inline(&self) -> MutexGuard<'_, VecDeque<SegmentDisplacement>> {
        self.superseded_inline
            .lock()
            .unwrap_or_else(|e| e.into_inner())
    }
}

impl RecordPublicationDirector {
    /// Seeds artifact births from the roots reopen loaded.
    pub(in crate::physical_runtime) fn seed_artifact_births(
        &self,
        roots: &[DurablePhysicalRootManifest],
    ) {
        self.roots.root_owner.seed_artifact_births(roots);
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
        // Finish the length snapshot before the loop locks the queue for each step.
        let pending = self.compaction.lock_superseded_inline().len();
        for _ in 0..limit.min(pending) {
            admit()?;
            let step = self.compaction.lock_superseded_inline().pop_front();
            let Some(step) = step else {
                break;
            };
            examined = examined.saturating_add(1);
            if let Err(denial) = self.charge_superseded_step(step) {
                self.compaction.lock_superseded_inline().push_back(step);
                failure.get_or_insert(denial);
            }
        }
        Ok((
            examined,
            !self.compaction.lock_superseded_inline().is_empty(),
            failure,
        ))
    }

    fn charge_superseded_step(
        &self,
        step: SegmentDisplacement,
    ) -> Result<(), PhysicalRetirementDenial> {
        use PhysicalRetirementDenial as Denial;
        let root = self.roots.root_owner.published_root();
        if root.last_inline_segment().is_some_and(|tail| {
            tail.segment_id().get() == step.segment_id && tail.generation().get() == step.generation
        }) {
            return Ok(());
        }
        let segment = PhysicalSegmentId::from_raw(step.segment_id)
            .map_err(|_| Denial::SupersededMembership)?;
        let page = u64::from(self.roots.format.declaration().page_size().bytes());
        let allocation = self
            .roots
            .residency
            .begin_operation(
                PhysicalOperationAllocationScope::Maintenance,
                NonZeroU64::new(page).expect("the admitted format has a positive page size"),
            )
            .map_err(Denial::SupersededResidency)?;
        let mut discovery = ManifestDiscoveryCounterSnapshot::default();
        let entries = SegmentMembershipReader::serving(
            self.roots.residency.clone(),
            self.roots.format,
            self.roots.access,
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
        let runtime = self.roots.runtime.upgrade().ok_or(Denial::Unresolved)?;
        let artifact = RetiredArtifact::Segment {
            segment: step.segment_id,
            generation: step.generation,
        };
        let artifacts = ServingRecordArtifacts::serving(
            runtime.executor.record_serving_media(),
            self.roots.residency.clone(),
        );
        if let Some(bytes) = artifacts
            .retained_bytes(artifact)
            .map_err(Denial::SupersededArtifact)?
        {
            self.roots
                .root_owner
                .restore_displaced(step.source_root, artifact, bytes);
        }
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::{ArenaCompactionOwner, SegmentDisplacement};

    #[test]
    fn supersession_admission_keeps_generations_beyond_the_former_ring_capacity() {
        let owner = ArenaCompactionOwner::default();
        let mut pending = owner.lock_superseded_inline();
        for generation in 1..=4_200 {
            pending.push_back(SegmentDisplacement {
                source_root: generation,
                segment_id: 1,
                generation,
            });
        }
        for generation in 1..=4_200 {
            assert_eq!(pending.pop_front().unwrap().generation, generation);
        }
        assert!(pending.pop_front().is_none());
    }
}
