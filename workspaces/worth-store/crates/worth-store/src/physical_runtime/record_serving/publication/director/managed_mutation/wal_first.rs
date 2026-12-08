//! WAL-first foreground commit: after the WAL barrier at the declared
//! strength, a plain record append commits in memory and is acknowledged.
//! No copy-on-write file is created, synchronized or renamed here; the next
//! checkpoint publishes the committed root.

use std::sync::Arc;

use super::indeterminate;
use crate::physical_runtime::durability::{
    CommittedRootDelta, CommittedRootInstallation, CommittedRootMembers, PhysicalMutationCheckpoint,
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

mod routing_fanout;
mod successor_frames;

use successor_frames::{RoutingRootFanout, SuccessorFrames};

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
        // An acquired root must itself reach media. Recovery must retain its
        // manifest even when this member was the last surviving WAL write.
        if prepared.successor_pin().is_some() || !prepared.commits_wal_first() {
            return self
                .publish_before_append(
                    attempt,
                    PhysicalMutationProvenNoEffectCause::AdmissionDeniedBeforeGroupSeal,
                    || true,
                )
                .map(|()| false);
        }
        if self.committed_backlog_due() {
            self.publish_before_append(
                attempt,
                PhysicalMutationProvenNoEffectCause::RetentionPressure,
                || self.committed_backlog_due(),
            )?;
        }
        Ok(true)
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
        let page = u64::from(self.roots.format.declaration().page_size().bytes());
        let root = planned
            .planned_root()
            .expect("data and root are planned together");
        let (selected, free) = self.roots.root_owner.snapshot();
        let charge = |successor: SuccessorFrames| {
            let frames = data_frames.saturating_add(successor.frames);
            (
                frames,
                data_bytes.saturating_add(successor.frames.saturating_mul(page)),
            )
        };
        let unread = successor_frames::bound(&selected, &free, root, RoutingRootFanout::Unread);
        let (mut frames, mut bytes) = charge(unread);
        if self.residency_holds_exact(frames, bytes) {
            return Ok(true);
        }
        // Only a charge that does not fit pays to read the routing root,
        // which can rule out the canonical repack the bound charged.
        if unread.routing_repack_charged {
            let fanout = self.routing_root_fanout(&selected);
            (frames, bytes) = charge(successor_frames::bound(&selected, &free, root, fanout));
            if self.residency_holds_exact(frames, bytes) {
                return Ok(true);
            }
        }
        self.publish_before_append(
            attempt,
            PhysicalMutationProvenNoEffectCause::RetentionPressure,
            || !self.residency_holds_exact(frames, bytes),
        )?;
        Ok(self.residency_holds_exact(frames, bytes))
    }

    /// Publishes the committed chain before this commit's WAL append, unless
    /// `still_due` no longer holds once this commit owns the publication
    /// serial. A background drain publishing it already is waited out with
    /// this commit's own cancellation and deadline live, and the bound is
    /// re-read after it rather than publishing what the drain left; a stop
    /// refuses before any effect, and a failed publication refuses with
    /// `failure`.
    fn publish_before_append(
        &self,
        attempt: &PhysicalMutationAttempt,
        failure: PhysicalMutationProvenNoEffectCause,
        still_due: impl Fn() -> bool,
    ) -> Result<(), PhysicalMutationProvenNoEffectCause> {
        match self.publish_committed_chain_unless(|| self.pre_seal_denial(attempt), still_due) {
            Ok(Ok(_)) => Ok(()),
            Ok(Err(_)) => Err(failure),
            Err(stop) => Err(stop),
        }
    }

    fn residency_holds_exact(&self, frames: u64, bytes: u64) -> bool {
        let (dirty_headroom, _) = self.roots.residency.dirty_frame_headroom();
        frames <= u64::from(dirty_headroom)
            && self
                .roots
                .root_owner
                .committed_chain_bytes()
                .saturating_add(bytes)
                <= self.roots.residency.resident_byte_limit()
    }

    pub(super) fn commit_managed_in_memory(
        &self,
        basis: PhysicalDurabilityGroupBasis,
        durable: WalDurablePhysicalMutation,
        attempt: &PhysicalMutationAttempt,
    ) -> Result<Arc<CompletedPhysicalMutationFact>, PhysicalMutationTerminalFact> {
        attempt.enter(PhysicalMutationProgressPhase::DataDispatch);
        let staged = self
            .roots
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
        let allocations = candidate.unreached_allocations();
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
                members: CommittedRootMembers::Live(members),
                source_root,
                root,
                metadata_bytes,
                frames: staged.frames,
                allocations,
                tail: staged.tail,
            },
            free_space,
            transition,
        };
        if let Err((installation, _)) = self.roots.root_owner.install_committed_root(installation) {
            // The WAL frame is durable but no root carries it: stop serving
            // and leave the member to recovery.
            discard(installation.delta.frames, ());
            if let Some(runtime) = self.roots.runtime.upgrade() {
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
        self.roots
            .mutations
            .reach_checkpoint(PhysicalMutationCheckpoint::AfterCommittedRootAdvance);
        Ok(completed)
    }
}
