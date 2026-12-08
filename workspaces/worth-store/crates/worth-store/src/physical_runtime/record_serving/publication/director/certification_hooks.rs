use super::RecordPublicationDirector;
use worth_store_physical_format::{DurableFreeSpaceManifestHeader, DurablePhysicalRootManifest};

impl RecordPublicationDirector {
    pub(in crate::physical_runtime) fn charged_growth_bytes(&self) -> u64 {
        self.roots.root_owner.charged_growth_bytes()
    }

    /// The next pre-seal mutation deadline check observes `span` elapsed.
    pub(in crate::physical_runtime) fn certification_elapse_next_mutation_deadline(
        &self,
        span: crate::physical_runtime::PhysicalDeadlineSpan,
    ) {
        self.roots
            .elapsed_deadline_span
            .store(span.get(), std::sync::atomic::Ordering::Release);
    }

    pub(in crate::physical_runtime) fn certification_stop_before_retirement_delete(&self) {
        self.retirement
            .stop_before_retirement_delete
            .store(true, std::sync::atomic::Ordering::Relaxed);
    }

    pub(in crate::physical_runtime) fn certification_stop_after_retirement_delete(&self) {
        self.retirement
            .stop_after_retirement_delete
            .store(true, std::sync::atomic::Ordering::Relaxed);
    }

    pub(in crate::physical_runtime) fn certification_public_segment_removal_rejected(
        &self,
    ) -> bool {
        let Some(displaced) = self.roots.root_owner.next_displaced() else {
            return false;
        };
        self.roots
            .root_work
            .certification_public_removal_rejected(displaced.artifact.files()[0])
            .unwrap_or(false)
    }

    pub(in crate::physical_runtime) fn checkpoint_capture_envelope_bytes(&self) -> Option<u64> {
        self.roots.root_owner.checkpoint_capture_envelope_bytes()
    }

    pub(in crate::physical_runtime) fn checkpoint_capture_custody_bytes(&self) -> Option<u64> {
        self.roots.root_owner.checkpoint_capture_custody_bytes()
    }

    pub(in crate::physical_runtime) fn pending_publication_count(&self) -> usize {
        self.roots.root_owner.pending_publication_count()
    }

    pub(in crate::physical_runtime) fn limit_candidate_growth_bytes(
        &self,
        usable_growth_bytes: u64,
    ) {
        let headroom_bytes = 64 * 1024;
        let profile = crate::physical_runtime::durability::PhysicalRetentionProfile::new(
            usable_growth_bytes
                .checked_add(headroom_bytes)
                .expect("usable growth plus headroom fits u64"),
            4_096,
            headroom_bytes,
            8,
        )
        .expect("growth limits withhold nonzero progress headroom");
        self.roots.root_owner.install_retention_profile(profile);
    }

    pub(in crate::physical_runtime) fn planning_snapshot(
        &self,
    ) -> (DurablePhysicalRootManifest, DurableFreeSpaceManifestHeader) {
        self.roots.root_owner.snapshot()
    }

    pub(in crate::physical_runtime) fn release_head_observation(
        &self,
    ) -> Option<crate::physical_runtime::durability::CertificationReleaseHeadObservation> {
        self.roots
            .root_owner
            .certification_release_head_observation()
    }

    pub(in crate::physical_runtime) fn fail_next_wal_member_before_effect(&self) {
        self.roots.wal.fail_next_member_before_effect();
    }

    pub(in crate::physical_runtime) fn fail_next_committed_frame_write(&self) {
        self.roots
            .fail_next_committed_frame_write
            .store(true, std::sync::atomic::Ordering::Release);
    }

    pub(in crate::physical_runtime) fn unpublished_committed_frames(&self) -> usize {
        self.roots.root_owner.unpublished_frame_count()
    }

    pub(in crate::physical_runtime) fn superseded_committed_frames(&self) -> usize {
        self.roots.root_owner.superseded_frame_count()
    }

    pub(in crate::physical_runtime) fn pause_mutation_at_for_certification(
        &self,
        checkpoint: crate::physical_runtime::durability::CertificationPhysicalMutationCheckpoint,
    ) -> crate::physical_runtime::durability::CertificationPhysicalMutationPauseGate {
        self.roots.mutations.pause_at(checkpoint)
    }
}
