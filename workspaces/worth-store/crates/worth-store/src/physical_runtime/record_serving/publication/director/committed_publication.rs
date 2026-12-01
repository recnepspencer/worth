//! Checkpoint-only root publication: the sole writer of WAL-first data,
//! manifest, root, selector and catalog files. It collapses the unpublished
//! committed chain into one published root. Every flush here is `Full`,
//! whatever the declared commit durability.

use std::collections::{BTreeSet, VecDeque};

use worth_store_physical_backend::ArtifactRangeWriteDurabilityRequirement;
use worth_store_physical_format::{
    DurablePhysicalRootManifest, DurableRootSelector, RecordArtifactFile, RootSelectorIdentity,
    RootSelectorRole,
};

use super::committed_liveness::CommittedChainLiveness;
use super::RecordPublicationDirector;
use crate::physical_runtime::durability::{
    CommittedRootDelta, PhysicalMutationCheckpoint, SupersededCommittedFrames,
};
use crate::physical_runtime::record_serving::{
    residency::{frame_ports::CandidateFrameRole, AdmittedDirtyFrame, PhysicalWritebackExecution},
    RecordPublicationStage, StagedCandidateFrame,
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
        // A collapse whose intermediate-root readers have since finished
        // releases the frames it held for them.
        self.root_owner.release_superseded_frames(None);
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
        let durable = chain
            .front()
            .expect("a taken chain is nonempty")
            .source_root
            .clone();
        let published_root = chain
            .back()
            .expect("a taken chain is nonempty")
            .root
            .clone();
        let (written, retained) = self.written_roots(&chain, &durable);
        // Only frames a written root reaches reach media; a frame only
        // unwritten intermediate roots read stays resident for their readers.
        let liveness = CommittedChainLiveness::of(
            &written,
            chain.iter().flat_map(|delta| delta.frames.iter()),
        );
        let relink = retained.generation() != published_root.generation() - 1;
        let last = chain.len() - 1;
        let mut superseded = Vec::new();
        let mut touched = BTreeSet::new();
        for (index, delta) in chain.iter_mut().enumerate() {
            for frame in std::mem::take(&mut delta.frames) {
                let live = match frame.role() {
                    // Only the published root's own selectors and catalog are
                    // written; an intermediate root is never selected.
                    CandidateFrameRole::RootSelectorCandidate
                    | CandidateFrameRole::CatalogCandidate => index == last,
                    _ => liveness
                        .as_ref()
                        .is_none_or(|liveness| liveness.keeps(frame.artifact())),
                };
                if !live {
                    superseded.push(frame);
                    continue;
                }
                let relinked = match frame.role() {
                    CandidateFrameRole::RootSelectorCandidate if relink => Some(
                        relink_to_retained_root(frame.bytes(), retained.generation())
                            .ok_or(CommittedPublicationFailure::FrameWriteback)?,
                    ),
                    _ => None,
                };
                touched.insert(frame.artifact());
                self.write_staged_frame(frame, relinked)?;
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
                source_generation: retained.generation(),
                current_generation: published.root.generation(),
                replacement,
                namespace_synchronization: namespace,
            };
        // The last root on media below the published one is its retained
        // predecessor: an unpinned intermediate root never reaches media.
        self.root_owner
            .advance_durable_root(published.root.clone(), retained, evidence);
        for delta in &chain {
            // Displaced sources become retirement candidates only now that a
            // published root no longer reads them.
            let written = written
                .iter()
                .any(|root| root.generation() == delta.root.generation());
            self.root_owner.settle_published_delta(delta, written);
            self.note_superseded_inline_generation(&delta.source_root, &delta.root);
        }
        self.root_owner
            .release_superseded_frames(SupersededCommittedFrames::between(
                durable.generation(),
                published_root.generation(),
                superseded,
            ));
        Ok(())
    }

    /// The roots checkpoint writes, oldest first: every durably pinned
    /// intermediate root (all of them while pins are unrestored) and the
    /// published root; and the published root's retained predecessor, the
    /// last of them below it or else the durable root the chain started from.
    fn written_roots(
        &self,
        chain: &VecDeque<CommittedRootDelta>,
        durable: &DurablePhysicalRootManifest,
    ) -> (
        Vec<DurablePhysicalRootManifest>,
        DurablePhysicalRootManifest,
    ) {
        let published = chain.back().expect("a taken chain is nonempty");
        let first = durable.generation() + 1;
        let last = published.root.generation() - 1;
        let pinned = (first <= last)
            .then(|| self.root_owner.pinned_roots_between(first, last))
            .flatten();
        let unrestored = first <= last && pinned.is_none();
        let written = chain
            .iter()
            .map(|delta| &delta.root)
            .filter(|root| {
                root.generation() == published.root.generation()
                    || unrestored
                    || pinned
                        .as_ref()
                        .is_some_and(|pinned| pinned.contains(&root.generation()))
            })
            .cloned()
            .collect::<Vec<_>>();
        let retained = written.iter().rev().nth(1).unwrap_or(durable).clone();
        (written, retained)
    }

    /// Writes one live staged frame. `replacement` carries the bytes of a
    /// selector relinked to the retained root; its stale resident copy is
    /// dropped rather than published.
    fn write_staged_frame(
        &self,
        frame: StagedCandidateFrame,
        replacement: Option<Vec<u8>>,
    ) -> Result<(), CommittedPublicationFailure> {
        let coordinate = frame.coordinate();
        let new_artifact = coordinate.offset() == 0
            || matches!(
                coordinate.artifact(),
                RecordArtifactFile::ExtentArena { .. }
            );
        if !new_artifact {
            debug_assert!(replacement.is_none(), "a selector starts its artifact");
            return self.write_back_staged_frame(frame);
        }
        let stage = match frame.role() {
            CandidateFrameRole::InlinePage | CandidateFrameRole::ExtentChunk => {
                RecordPublicationStage::CandidateDataWrite
            }
            _ => RecordPublicationStage::ManifestSynchronization,
        };
        let relinked = replacement.is_some();
        let bytes = replacement.unwrap_or_else(|| frame.bytes().to_vec());
        self.mutation
            .prepare_new_artifact(stage, coordinate, bytes)
            .and_then(|prepared| prepared.execute())
            .map_err(|_| CommittedPublicationFailure::FrameWriteback)?;
        if relinked {
            frame.discard();
            return Ok(());
        }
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

/// Re-encodes a selector of the published root so it links to `retained`,
/// the last root on media below it, instead of an intermediate root that was
/// never written. Both selectors stay reciprocal.
fn relink_to_retained_root(bytes: &[u8], retained: u64) -> Option<Vec<u8>> {
    let selector = DurableRootSelector::decode(bytes).ok()?;
    let retained_identity = RootSelectorIdentity::new(retained)?;
    let relinked = match selector.role() {
        RootSelectorRole::Previous => DurableRootSelector::new(
            selector.store_identity(),
            selector.format(),
            retained_identity,
            RootSelectorRole::Previous,
            retained,
            selector.linked_selector(),
            selector.linked_root_generation(),
        ),
        RootSelectorRole::Current => DurableRootSelector::new(
            selector.store_identity(),
            selector.format(),
            selector.identity(),
            RootSelectorRole::Current,
            selector.root_generation(),
            Some(retained_identity),
            Some(retained),
        ),
    }?;
    Some(relinked.encode().to_vec())
}
