//! WAL-first foreground commit: after the WAL barrier at the declared
//! strength, a plain record append commits in memory and is acknowledged.
//! No copy-on-write file is created, synchronized or renamed here; the next
//! checkpoint publishes the committed root.

use std::sync::Arc;

use super::indeterminate;
use crate::physical_runtime::durability::{
    CommittedRootDelta, CommittedRootInstallation, PhysicalMutationCheckpoint,
};
use crate::physical_runtime::record_serving::publication::director::RecordPublicationDirector;
use crate::physical_runtime::record_serving::publication::director::committed_staging::{
    StagingFailure, discard,
};
use crate::physical_runtime::{
    CompletedPhysicalMutationFact, PhysicalDurabilityGroupBasis, PhysicalMutationAttempt,
    PhysicalMutationIndeterminateStage, PhysicalMutationProgressPhase,
    PhysicalMutationTerminalFact, PreparedPhysicalMutation, WalDurablePhysicalMutation,
};

/// Plain record appends commit WAL-first. Rewrites, copies, Blob control
/// records, released heads and duplicate retries keep per-commit root
/// publication, which first publishes any committed chain.
pub(super) fn commits_wal_first(prepared: &PreparedPhysicalMutation) -> bool {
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

impl RecordPublicationDirector {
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
        self.mutations
            .reach_checkpoint(PhysicalMutationCheckpoint::AfterCommittedRootAdvance);
        Ok(completed)
    }
}
