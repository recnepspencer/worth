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
use crate::physical_runtime::record_serving::StagedCandidateFrame;
use crate::physical_runtime::{
    PhysicalEffectIdentity, PhysicalRootPublicationWorkAction, PhysicalRootPublicationWorkScope,
    PhysicalWorkEffectFate, PhysicalWorkSettlementEvidence,
};

/// How often a commit waiting out a publication rechecks its own stops.
const PUBLICATION_POLL: std::time::Duration = std::time::Duration::from_millis(20);

/// Soft: half the checkpoint memory limit of committed resident bytes, or
/// under half the dirty-frame ceiling left. Hard: the whole memory limit, or
/// under a quarter of the ceiling left.
#[derive(Clone, Copy)]
enum BacklogBound {
    Soft,
    Hard,
}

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
        self.publish_holding_serial()
    }

    /// The same publication for a commit before its own WAL append. It takes
    /// the serial only between publications; while a background drain holds
    /// it, the commit waits with `stopped` rechecked every poll, and a stop
    /// refuses before any effect.
    pub(super) fn publish_committed_chain_unless<Stop>(
        &self,
        mut stopped: impl FnMut() -> Option<Stop>,
    ) -> Result<Result<bool, CommittedPublicationFailure>, Stop> {
        loop {
            if let Some(stop) = stopped() {
                return Err(stop);
            }
            if let Some(_serial) = self
                .root_owner
                .claim_committed_publication_within(PUBLICATION_POLL)
            {
                if let Some(stop) = stopped() {
                    return Err(stop);
                }
                return Ok(self.publish_holding_serial());
            }
        }
    }

    /// The caller holds the committed-publication serial.
    fn publish_holding_serial(&self) -> Result<bool, CommittedPublicationFailure> {
        // A collapse whose intermediate-root readers have since finished
        // releases the frames it held for them.
        self.root_owner.release_superseded_frames(None);
        // A published root may cover only WAL bytes a power loss keeps. The
        // flush follows the take: every taken delta's WAL frame was written
        // before it installed, so the flush covers the whole chain.
        let Some((chain, _charge)) = self
            .root_owner
            .take_committed_chain()
            .map_err(|()| CommittedPublicationFailure::EarlierCollapseStopped)?
        else {
            return Ok(false);
        };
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

    /// Chain publication for a background drainer, with its public failure.
    pub(in crate::physical_runtime) fn publish_committed_backlog(
        &self,
    ) -> Result<bool, crate::physical_runtime::PhysicalCommittedBacklogFailure> {
        use crate::physical_runtime::PhysicalCommittedBacklogFailure as Failure;
        self.publish_committed_chain()
            .map_err(|failure| match failure {
                CommittedPublicationFailure::WalFlush => Failure::WalFlush,
                _ => Failure::PublicationStopped,
            })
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
    /// WAL-first commit it compacts. A checkpoint first pre-drains, so this
    /// publication writes only what installed after the pre-drain took.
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

    /// Whether the next WAL-first commit publishes the backlog before its
    /// own WAL append, on its own worker. Inline, that is the soft bound;
    /// while a background drainer holds the delegation, only the hard bound,
    /// so a commit waits only when writers outrun the drain.
    pub(super) fn committed_backlog_due(&self) -> bool {
        let bound = if self.root_owner.backlog_drain_delegated() {
            BacklogBound::Hard
        } else {
            BacklogBound::Soft
        };
        self.committed_backlog_reaches(bound)
    }

    /// Whether the backlog has reached the soft bound at which a background
    /// drainer publishes it.
    pub(in crate::physical_runtime) fn committed_backlog_drain_due(&self) -> bool {
        self.committed_backlog_reaches(BacklogBound::Soft)
    }

    pub(in crate::physical_runtime) fn committed_backlog_bytes(&self) -> u64 {
        self.root_owner.committed_chain_bytes()
    }

    pub(in crate::physical_runtime) fn delegate_committed_backlog_drain(
        &self,
    ) -> Option<crate::physical_runtime::durability::CommittedDrainDelegation> {
        self.root_owner.delegate_backlog_drain()
    }

    /// Committed resident bytes against the checkpoint memory limit, and the
    /// pool's dirty-frame headroom against its ceiling. Bytes a publication
    /// in flight has taken still count: they stay resident until it ends.
    fn committed_backlog_reaches(&self, bound: BacklogBound) -> bool {
        let memory = self
            .durability
            .checkpoint_policy()
            .memory_limit()
            .get()
            .get();
        let (headroom, limit) = self.residency.dirty_frame_headroom();
        let (memory_share, headroom_share) = match bound {
            BacklogBound::Soft => (memory / 2, limit / 2),
            BacklogBound::Hard => (memory, limit / 4),
        };
        let (has_backlog, backlog_bytes) = self.root_owner.committed_backlog_state();
        has_backlog && (backlog_bytes >= memory_share || headroom < headroom_share)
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
        let last = chain.len() - 1;
        let mut pending = chain
            .iter_mut()
            .map(|delta| std::mem::take(&mut delta.frames).into_iter())
            .collect::<Vec<_>>();
        let mut superseded = Vec::new();
        let mut touched = BTreeSet::new();
        for index in 0..pending.len() {
            while let Some(frame) = pending[index].next() {
                let live = liveness
                    .as_ref()
                    .is_none_or(|liveness| liveness.keeps(frame.artifact()));
                if !live {
                    superseded.push(frame);
                    continue;
                }
                let artifact = frame.artifact();
                if let Err((failure, returned)) =
                    self.write_staged_frame(frame, &chain[index].allocations)
                {
                    let unwritten = returned.into_iter().chain(pending.into_iter().flatten());
                    return Err(self.park_failed_collapse(failure, unwritten.chain(superseded)));
                }
                touched.insert(artifact);
            }
            // Only the published root is selected, so only its tail is
            // written, linked to the root retained below it: an intermediate
            // root is never selected and stages no tail.
            if index == last {
                match self.write_selection_tail(chain[index].tail, retained.generation()) {
                    Ok(artifacts) => touched.extend(artifacts),
                    Err(failure) => return Err(self.park_failed_collapse(failure, superseded)),
                }
            }
            self.mutations
                .reach_checkpoint(PhysicalMutationCheckpoint::DuringCheckpointFrameWriteback);
        }
        let published = chain.back().expect("a taken chain is nonempty");
        let identity = published.identity;
        let finish = || -> Result<_, CommittedPublicationFailure> {
            self.synchronize_touched_artifacts(identity, touched)?;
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
        let reached = self.retain_intermediate_reader_frames(&chain, superseded);
        self.root_owner
            .release_superseded_frames(SupersededCommittedFrames::between(
                durable.generation(),
                published_root.generation(),
                reached,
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

    /// Synchronizes every touched artifact before the catalog replacement
    /// (`candidate_synchronization`); any synchronization that failed, or
    /// that no worker took after a failure, refuses the publication.
    fn synchronize_touched_artifacts(
        &self,
        identity: crate::physical_runtime::durability::PhysicalRootPublicationIdentity,
        touched: BTreeSet<worth_store_physical_format::RecordArtifactFile>,
    ) -> Result<(), CommittedPublicationFailure> {
        const FAILED: CommittedPublicationFailure =
            CommittedPublicationFailure::ArtifactSynchronization;
        let scopes = touched
            .into_iter()
            .map(|artifact| {
                let action =
                    PhysicalRootPublicationWorkAction::SynchronizeCandidateArtifact { artifact };
                PhysicalRootPublicationWorkScope::new(identity, action).ok_or(FAILED)
            })
            .collect::<Result<Vec<_>, _>>()?;
        let results = self.synchronize_candidate_artifacts(&scopes);
        super::candidate_synchronization::every_effect_completed(&results)
            .then_some(())
            .ok_or(FAILED)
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
