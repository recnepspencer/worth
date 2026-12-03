//! WAL-first foreground commit: after the WAL barrier at the declared
//! strength, a plain record append commits in memory and is acknowledged.
//! No copy-on-write file is created, synchronized or renamed here; the next
//! checkpoint publishes the committed root.

use std::sync::Arc;

use super::indeterminate;
use crate::physical_runtime::durability::{
    CommittedRootDelta, CommittedRootInstallation, PhysicalMutationCheckpoint,
};
use crate::physical_runtime::record_serving::publication::director::committed_staging::{
    discard, StagingFailure,
};
use crate::physical_runtime::record_serving::publication::director::RecordPublicationDirector;
use crate::physical_runtime::{
    CompletedPhysicalMutationFact, PhysicalDurabilityGroupBasis, PhysicalMutationAttempt,
    PhysicalMutationIndeterminateStage, PhysicalMutationProgressPhase,
    PhysicalMutationProvenNoEffectCause, PhysicalMutationTerminalFact, PreparedPhysicalMutation,
    WalDurablePhysicalMutation,
};

/// Plain record appends commit WAL-first. Rewrites, copies, Blob control
/// records, released heads and duplicate retries keep per-commit root
/// publication, which first publishes any committed chain.
fn commits_wal_first(prepared: &PreparedPhysicalMutation) -> bool {
    prepared.disposition()
        != crate::physical_runtime::record_serving::publication::PhysicalMutationAdmissionDisposition::DuplicateUnresolved
        && prepared.blob_record_kind().is_none()
        && !prepared.data_is_planned()
        && !prepared.selected_segment_rewrite()
        && prepared.rewrite_pages() == 0
        && prepared.rewrite_anchor().is_none()
        && prepared.extent_rewrite_source().is_none()
        && prepared.extent_copy_source().is_none()
        && prepared.sealed_page_repack().is_none()
        && prepared.released_drop_basis().is_none()
        && prepared.released_control_placement().is_none()
}

/// Pages a WAL-first commit holds resident beside its data frames: the
/// successor root's frames (a path copy per manifest tree, the root and
/// free-space manifests, both selectors and the catalog).
const COMMITTED_ROOT_PAGES: u64 = 24;

/// Extent chunk framing overhead per page (`48 + 64` bytes in `extent_placement`).
const EXTENT_CHUNK_OVERHEAD: u64 = 112;

impl RecordPublicationDirector {
    /// Whether `prepared` commits WAL-first. Anything else publishes the
    /// committed chain first, so its own root builds on a published root. A
    /// WAL-first commit keeps its frames dirty until checkpoint: when the
    /// backlog is due, or the pool cannot hold the backlog and this commit's
    /// frames, the backlog is published first, before this commit's WAL
    /// append and its acknowledgement; a pool that cannot hold even this one
    /// commit's frames publishes it per commit.
    pub(super) fn wal_first_admission(
        &self,
        prepared: &PreparedPhysicalMutation,
        attempt: &PhysicalMutationAttempt,
    ) -> Result<bool, PhysicalMutationProvenNoEffectCause> {
        if !commits_wal_first(prepared) {
            return self
                .publish_before_append(
                    attempt,
                    PhysicalMutationProvenNoEffectCause::AdmissionDeniedBeforeGroupSeal,
                )
                .map(|()| false);
        }
        if self.committed_backlog_due() || !self.residency_holds_committed(prepared) {
            self.publish_before_append(
                attempt,
                PhysicalMutationProvenNoEffectCause::RetentionPressure,
            )?;
        }
        Ok(self.residency_holds_committed(prepared))
    }

    /// Re-verifies WAL-first dirty-frame and resident-byte headroom against
    /// the exact planned data frames after `plan_prepared_group_for_wal` and
    /// before the WAL append. Publishes any committed backlog if needed; if
    /// this commit alone still exceeds headroom, returns `Ok(false)` with the
    /// backlog already published so the caller publishes per commit.
    pub(super) fn wal_first_planned_admission(
        &self,
        planned: &PreparedPhysicalMutation,
        attempt: &PhysicalMutationAttempt,
    ) -> Result<bool, PhysicalMutationProvenNoEffectCause> {
        let Some((data_frames, data_bytes)) = planned.planned_frame_count_and_bytes() else {
            return Ok(false);
        };
        let page = u64::from(self.format.declaration().page_size().bytes());
        let frames = data_frames.saturating_add(COMMITTED_ROOT_PAGES);
        let bytes = data_bytes.saturating_add(COMMITTED_ROOT_PAGES.saturating_mul(page));
        if self.residency_holds_exact(frames, bytes) {
            return Ok(true);
        }
        self.publish_before_append(
            attempt,
            PhysicalMutationProvenNoEffectCause::RetentionPressure,
        )?;
        Ok(self.residency_holds_exact(frames, bytes))
    }

    /// Publishes the committed chain before this commit's WAL append. A
    /// background drain publishing it already is waited out with this
    /// commit's own cancellation and deadline live; a stop refuses before any
    /// effect, and a failed publication refuses with `failure`.
    fn publish_before_append(
        &self,
        attempt: &PhysicalMutationAttempt,
        failure: PhysicalMutationProvenNoEffectCause,
    ) -> Result<(), PhysicalMutationProvenNoEffectCause> {
        match self.publish_committed_chain_unless(|| self.pre_seal_denial(attempt)) {
            Ok(Ok(_)) => Ok(()),
            Ok(Err(_)) => Err(failure),
            Err(stop) => Err(stop),
        }
    }

    /// Conservative pre-planning check for backlog flushing before planning.
    fn residency_holds_committed(&self, prepared: &PreparedPhysicalMutation) -> bool {
        let page = u64::from(self.format.declaration().page_size().bytes());
        let chunk_payload = page.saturating_sub(EXTENT_CHUNK_OVERHEAD).max(1);
        let records = u64::from(prepared.resources().record_count());
        let pages = prepared
            .resources()
            .payload_bytes()
            .div_ceil(chunk_payload)
            .saturating_add(records)
            .saturating_add(COMMITTED_ROOT_PAGES);
        self.residency_holds_exact(pages, pages.saturating_mul(page))
    }

    fn residency_holds_exact(&self, frames: u64, bytes: u64) -> bool {
        let (dirty_headroom, _) = self.residency.dirty_frame_headroom();
        frames <= u64::from(dirty_headroom)
            && self
                .root_owner
                .committed_chain_bytes()
                .saturating_add(bytes)
                <= self.residency.resident_byte_limit()
    }

    pub(super) fn commit_managed_in_memory(
        &self,
        basis: PhysicalDurabilityGroupBasis,
        durable: WalDurablePhysicalMutation,
        attempt: &PhysicalMutationAttempt,
    ) -> Result<Arc<CompletedPhysicalMutationFact>, PhysicalMutationTerminalFact> {
        attempt.enter(PhysicalMutationProgressPhase::DataDispatch);
        let staged = self
            .stage_committed_member(basis, durable)
            .map_err(|failure| {
                let stage = match failure {
                    StagingFailure::Data => PhysicalMutationIndeterminateStage::DataDispatch,
                    StagingFailure::RootPreparation => {
                        PhysicalMutationIndeterminateStage::RootPreparation
                    }
                };
                indeterminate(attempt, stage, 1)
            })?;
        attempt.enter(PhysicalMutationProgressPhase::CurrentRootAdvance);
        let (group, members, mut candidate, transition) = staged.root.into_parts();
        let metadata_bytes = candidate.retained_routing_metadata_bytes();
        candidate.commit_arena_reservations();
        let (source_root, free_space, root, _artifacts, _observation) = candidate.into_root_parts();
        let member = members
            .as_slice()
            .first()
            .expect("a managed group has one member");
        debug_assert_eq!(member.mutation_identity(), attempt.identity());
        let completed = CompletedPhysicalMutationFact::from_root_member(
            member,
            attempt.fingerprint(),
            root.generation(),
        );
        #[cfg(any(test, feature = "certification-test-authority"))]
        let root_generation = root.generation();
        let installation = CommittedRootInstallation {
            delta: CommittedRootDelta {
                identity: transition.identity(),
                group,
                members,
                source_root,
                root,
                metadata_bytes,
                frames: staged.frames,
            },
            free_space,
            transition,
        };
        if let Err((installation, _)) = self.root_owner.install_committed_root(installation) {
            // The WAL frame is durable but no root carries it: stop serving
            // and leave the member to recovery.
            discard(installation.delta.frames, ());
            if let Some(runtime) = self.runtime.upgrade() {
                runtime.health.revoke();
            }
            return Err(indeterminate(
                attempt,
                PhysicalMutationIndeterminateStage::CurrentRootAdvance,
                1,
            ));
        }
        #[cfg(any(test, feature = "certification-test-authority"))]
        crate::physical_runtime::barrier_trace::record_physical_barrier(
            crate::physical_runtime::barrier_trace::PhysicalBarrierEvent::CommittedRootAdvanced {
                root_generation,
            },
        );
        self.mutations
            .reach_checkpoint(PhysicalMutationCheckpoint::AfterCommittedRootAdvance);
        Ok(completed)
    }
}
