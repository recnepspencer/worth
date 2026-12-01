//! Checkpoint-only root publication: the sole writer of WAL-first data,
//! manifest, root, selector and catalog files. It collapses the unpublished
//! committed chain into one published root. Every flush here is `Full`,
//! whatever the declared commit durability.

mod frame_writes;

use std::collections::{BTreeSet, VecDeque};

use worth_store_physical_format::DurablePhysicalRootManifest;

use super::committed_liveness::CommittedChainLiveness;
use super::RecordPublicationDirector;
use crate::physical_runtime::durability::{
    CommittedRootDelta, PhysicalMutationCheckpoint, SupersededCommittedFrames,
};
use crate::physical_runtime::record_serving::{
    residency::frame_ports::CandidateFrameRole, StagedCandidateFrame,
};
use crate::physical_runtime::{
    PhysicalEffectIdentity, PhysicalRootPublicationWorkAction, PhysicalRootPublicationWorkScope,
    PhysicalWorkEffectFate, PhysicalWorkSettlementEvidence,
};
use frame_writes::relink_to_retained_root;

/// The step at which checkpoint publication of the committed chain stopped.
/// Any stop after the first write revokes serving: the committed root stays
/// the readers' root, but no further root may be published over it.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(in crate::physical_runtime) enum CommittedPublicationFailure {
    /// An earlier collapse stopped after taking its chain: the committed
    /// root never reached media and no root may be published over it.
    EarlierCollapseStopped,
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
            return if self.root_owner.committed_root_published() {
                Ok(false)
            } else {
                Err(CommittedPublicationFailure::EarlierCollapseStopped)
            };
        }
        // A published root may cover only WAL bytes a power loss keeps. The
        // flush follows the take: every taken delta's WAL frame was written
        // before it installed, so the flush covers the whole chain.
        let chain = self.root_owner.take_committed_chain();
        if self.wal_barrier.flush_unflushed_tail().is_err() {
            // Nothing was written: the chain goes back ahead of any delta
            // installed since, and the committed root stays unpublished.
            self.root_owner.restore_committed_chain(chain);
            return Err(CommittedPublicationFailure::WalFlush);
        }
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

    /// Fully flushes every WAL byte acknowledged without a full flush.
    pub(in crate::physical_runtime) fn flush_unflushed_wal(
        &self,
    ) -> Result<(), CommittedPublicationFailure> {
        self.wal_barrier
            .flush_unflushed_tail()
            .map_err(|_| CommittedPublicationFailure::WalFlush)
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

    /// The soft backlog threshold: half the checkpoint memory limit of
    /// committed resident bytes, or under half the pool's dirty-frame
    /// ceiling left. The next WAL-first commit publishes the backlog before
    /// its own WAL append, on its own worker, so no publication races a
    /// caller's next read, preparation or checkpoint.
    pub(super) fn committed_backlog_due(&self) -> bool {
        let memory = self
            .durability
            .checkpoint_policy()
            .memory_limit()
            .get()
            .get();
        let (headroom, limit) = self.residency.dirty_frame_headroom();
        self.root_owner.has_committed_chain()
            && (self.root_owner.committed_chain_bytes() >= memory / 2 || headroom < limit / 2)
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
        let mut pending = chain
            .iter_mut()
            .map(|delta| std::mem::take(&mut delta.frames).into_iter())
            .collect::<Vec<_>>();
        let mut superseded = Vec::new();
        let mut touched = BTreeSet::new();
        for index in 0..pending.len() {
            while let Some(frame) = pending[index].next() {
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
                let artifact = frame.artifact();
                let written = match frame.role() {
                    CandidateFrameRole::RootSelectorCandidate if relink => {
                        match relink_to_retained_root(frame.bytes(), retained.generation()) {
                            Some(bytes) => self.write_staged_frame(frame, Some(bytes)),
                            None => Err((CommittedPublicationFailure::FrameWriteback, Some(frame))),
                        }
                    }
                    _ => self.write_staged_frame(frame, None),
                };
                if let Err((failure, returned)) = written {
                    let unwritten = returned.into_iter().chain(pending.into_iter().flatten());
                    return Err(self.park_failed_collapse(failure, unwritten.chain(superseded)));
                }
                touched.insert(artifact);
            }
            self.mutations
                .reach_checkpoint(PhysicalMutationCheckpoint::DuringCheckpointFrameWriteback);
        }
        let published = chain.back().expect("a taken chain is nonempty");
        let identity = published.identity;
        let finish = || -> Result<_, CommittedPublicationFailure> {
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
            Ok((replacement, namespace))
        };
        let (replacement, namespace) = match finish() {
            Ok(effects) => effects,
            // Every live frame is written and clean; intermediate-root
            // readers still read the superseded ones.
            Err(failure) => return Err(self.park_failed_collapse(failure, superseded)),
        };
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

    /// A collapse stopped with `unwritten` frames still dirty: the committed
    /// root (or an intermediate one) reads them, so they stay resident until
    /// the runtime stops rather than being dropped mid-flight.
    fn park_failed_collapse(
        &self,
        failure: CommittedPublicationFailure,
        unwritten: impl IntoIterator<Item = StagedCandidateFrame>,
    ) -> CommittedPublicationFailure {
        self.root_owner
            .park_unpublished_frames(unwritten.into_iter().collect());
        failure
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
