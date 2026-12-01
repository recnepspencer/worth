//! Checkpoint-only root publication: the sole writer of WAL-first data,
//! manifest, root, selector and catalog files. It collapses the unpublished
//! committed chain into one published root. Every flush here is `Full`,
//! whatever the declared commit durability.

use std::collections::{BTreeSet, VecDeque};

use worth_store_physical_backend::ArtifactRangeWriteDurabilityRequirement;
use worth_store_physical_format::RecordArtifactFile;

use super::RecordPublicationDirector;
use crate::physical_runtime::durability::{CommittedRootDelta, PhysicalMutationCheckpoint};
use crate::physical_runtime::record_serving::{
    RecordPublicationStage, StagedCandidateFrame,
    residency::{AdmittedDirtyFrame, PhysicalWritebackExecution, frame_ports::CandidateFrameRole},
};
use crate::physical_runtime::{
    PhysicalEffectIdentity, PhysicalRootPublicationWorkAction, PhysicalRootPublicationWorkScope,
    PhysicalWorkEffectFate, PhysicalWorkSettlementEvidence,
};

/// The step at which checkpoint publication of the committed chain stopped.
/// Any stop after the first write revokes serving: the committed root stays
/// the readers' root, but no further root may be published over it.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(in crate::physical_runtime) enum CommittedPublicationFailure {
    WalFlush,
    FrameWriteback,
    ArtifactSynchronization,
    CatalogReplacement,
    NamespaceSynchronization,
}

impl RecordPublicationDirector {
    /// Publishes every unpublished committed delta as one root. Returns
    /// whether a root was published; an empty chain publishes nothing.
    pub(in crate::physical_runtime) fn publish_committed_chain(
        &self,
    ) -> Result<bool, CommittedPublicationFailure> {
        let _serial = self.root_owner.lock_committed_publication();
        if !self.root_owner.has_committed_chain() {
            return Ok(false);
        }
        // A published root may cover only WAL bytes a power loss keeps.
        self.wal_barrier
            .flush_unflushed_tail()
            .map_err(|_| CommittedPublicationFailure::WalFlush)?;
        let chain = self.root_owner.take_committed_chain();
        match self.publish_taken_chain(chain) {
            Ok(()) => Ok(true),
            Err(failure) => {
                if let Some(runtime) = self.runtime.upgrade() {
                    runtime.health.revoke();
                }
                Err(failure)
            }
        }
    }

    /// Fences WAL-first installs, then publishes the chain: the checkpoint
    /// that holds the fence certifies a root containing every completed
    /// WAL-first commit it compacts.
    pub(in crate::physical_runtime) fn fence_and_publish_committed_chain(
        &self,
    ) -> Result<
        crate::physical_runtime::durability::CommittedInstallFence,
        CommittedPublicationFailure,
    > {
        let fence = self.root_owner.fence_committed_installs();
        self.publish_committed_chain()?;
        Ok(fence)
    }

    /// Soft backlog threshold: half the checkpoint memory limit of committed
    /// resident bytes schedules a background publication after the
    /// acknowledgement. The hard threshold (the whole limit) makes the next
    /// commit wait for that publication before it is admitted.
    pub(in crate::physical_runtime) fn publish_committed_chain_if_due(&self) {
        let memory = self
            .durability
            .checkpoint_policy()
            .memory_limit()
            .get()
            .get();
        let (headroom, limit) = self.residency.dirty_frame_headroom();
        if self.root_owner.committed_chain_bytes() >= memory / 2 || headroom < limit / 2 {
            let _ = self.publish_committed_chain();
        }
    }

    /// The whole memory limit, or under a quarter of the pool's dirty-frame
    /// ceiling left, admits no further WAL-first commit until published.
    pub(super) fn committed_backlog_at_hard_limit(&self) -> bool {
        let memory = self
            .durability
            .checkpoint_policy()
            .memory_limit()
            .get()
            .get();
        let (headroom, limit) = self.residency.dirty_frame_headroom();
        self.root_owner.has_committed_chain()
            && (self.root_owner.committed_chain_bytes() >= memory || headroom < limit / 4)
    }

    fn publish_taken_chain(
        &self,
        mut chain: VecDeque<CommittedRootDelta>,
    ) -> Result<(), CommittedPublicationFailure> {
        let last = chain.len() - 1;
        let mut touched = BTreeSet::new();
        for (index, delta) in chain.iter_mut().enumerate() {
            for frame in std::mem::take(&mut delta.frames) {
                let publication_only = matches!(
                    frame.role(),
                    CandidateFrameRole::RootSelectorCandidate
                        | CandidateFrameRole::CatalogCandidate
                );
                if publication_only && index != last {
                    // Only the collapsed root's own selectors and catalog are
                    // published; an intermediate root is never selected.
                    let _ = frame.into_resident().discard_candidate();
                    continue;
                }
                touched.insert(frame.artifact());
                self.write_staged_frame(frame)?;
            }
            self.mutations
                .reach_checkpoint(PhysicalMutationCheckpoint::DuringCheckpointFrameWriteback);
        }
        let published = chain.back().expect("a taken chain is nonempty");
        let identity = published.identity;
        for artifact in touched {
            self.execute_root_work(
                identity,
                PhysicalRootPublicationWorkAction::SynchronizeCandidateArtifact { artifact },
                CommittedPublicationFailure::ArtifactSynchronization,
            )?;
        }
        let replacement = self.execute_root_work(
            identity,
            PhysicalRootPublicationWorkAction::ReplaceBootstrapCatalog,
            CommittedPublicationFailure::CatalogReplacement,
        )?;
        let namespace = self.execute_root_work(
            identity,
            PhysicalRootPublicationWorkAction::SynchronizeParentNamespace,
            CommittedPublicationFailure::NamespaceSynchronization,
        )?;
        let evidence =
            crate::physical_runtime::PhysicalRootNamespaceDurabilityEvidence::PublishedCurrentRoot {
                group: published.group,
                source_generation: published.source_root.generation(),
                current_generation: published.root.generation(),
                replacement,
                namespace_synchronization: namespace,
            };
        self.root_owner.advance_durable_root(
            published.root.clone(),
            published.source_root.clone(),
            evidence,
        );
        for delta in &chain {
            // Displaced sources become retirement candidates only now that a
            // published root no longer reads them.
            self.root_owner.settle_published_delta(delta);
            self.note_superseded_inline_generation(&delta.source_root, &delta.root);
        }
        Ok(())
    }

    fn write_staged_frame(
        &self,
        frame: StagedCandidateFrame,
    ) -> Result<(), CommittedPublicationFailure> {
        let coordinate = frame.coordinate();
        let new_artifact = coordinate.offset() == 0
            || matches!(
                coordinate.artifact(),
                RecordArtifactFile::ExtentArena { .. }
            );
        if !new_artifact {
            return self.write_back_staged_frame(frame);
        }
        let stage = match frame.role() {
            CandidateFrameRole::InlinePage | CandidateFrameRole::ExtentChunk => {
                RecordPublicationStage::CandidateDataWrite
            }
            _ => RecordPublicationStage::ManifestSynchronization,
        };
        self.mutation
            .prepare_new_artifact(stage, coordinate, frame.bytes().to_vec())
            .and_then(|prepared| prepared.execute())
            .map_err(|_| CommittedPublicationFailure::FrameWriteback)?;
        frame
            .into_resident()
            .complete_candidate_publication(self.residency.candidate_clean())
            .map(drop)
            .map_err(|_| CommittedPublicationFailure::FrameWriteback)
    }

    fn write_back_staged_frame(
        &self,
        frame: StagedCandidateFrame,
    ) -> Result<(), CommittedPublicationFailure> {
        let coordinate = frame.coordinate();
        let writeback = self.residency.writeback();
        let dirty = AdmittedDirtyFrame::candidate(coordinate, frame.into_resident());
        let failed = |_| CommittedPublicationFailure::FrameWriteback;
        let prepared = writeback
            .prepare(
                dirty,
                ArtifactRangeWriteDurabilityRequirement::BufferedWrite,
            )
            .map_err(failed)?;
        let ready = writeback.request_ready(prepared).map_err(failed)?;
        let admitted = writeback.admit(ready, None).map_err(failed)?;
        match writeback.execute(admitted).map_err(failed)? {
            PhysicalWritebackExecution::Clean(_) => Ok(()),
            _ => Err(CommittedPublicationFailure::FrameWriteback),
        }
    }

    fn execute_root_work(
        &self,
        identity: crate::physical_runtime::durability::PhysicalRootPublicationIdentity,
        action: PhysicalRootPublicationWorkAction,
        failure: CommittedPublicationFailure,
    ) -> Result<PhysicalEffectIdentity, CommittedPublicationFailure> {
        let scope = PhysicalRootPublicationWorkScope::new(identity, action).ok_or(failure)?;
        let settled = self.root_work.execute(scope).map_err(|_| failure)?;
        match settled.evidence() {
            PhysicalWorkSettlementEvidence::PublicationEffect { .. }
                if settled.evidence().fate() == PhysicalWorkEffectFate::PublicationCompleted =>
            {
                settled.effect_identity().ok_or(failure)
            }
            _ => Err(failure),
        }
    }
}
