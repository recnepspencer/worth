//! Checkpoint-only root publication: the sole writer of WAL-first data,
//! manifest, root, selector and catalog files. It collapses the unpublished
//! committed chain into one published root. Every flush here is `Full`,
//! whatever the declared commit durability.

mod frame_writes;
mod root_retention;

use super::RootStateOwner;
use std::collections::{BTreeSet, VecDeque};

use worth_store_physical_format::DurablePhysicalRootManifest;

use super::super::RecordPublicationDirector;
use super::committed_liveness::CommittedChainLiveness;
use crate::physical_runtime::durability::{
    CommittedRootDelta, PhysicalMutationCheckpoint, SuccessorRootTransition,
    SupersededCommittedFrames,
};
use crate::physical_runtime::record_serving::StagedCandidateFrame;
use crate::physical_runtime::PhysicalRootPublicationWorkAction;

/// How often a commit waiting out a publication rechecks its own stops.
const PUBLICATION_POLL: std::time::Duration = std::time::Duration::from_millis(20);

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
    /// The published root did not materialize as the successor of the root
    /// on media: its lineage or synchronization evidence disagreed.
    SuccessorLineage,
}

impl RootStateOwner {
    /// Publishes every unpublished committed delta as one root. Returns
    /// whether a root was published; an empty chain publishes nothing.
    pub(in super::super) fn publish_committed_chain(
        &self,
        note_supersession: &dyn Fn(&DurablePhysicalRootManifest, &DurablePhysicalRootManifest),
    ) -> Result<bool, CommittedPublicationFailure> {
        let _serial = self.root_owner.lock_committed_publication();
        self.publish_holding_serial(note_supersession)
    }

    /// The same publication for a commit before its own WAL append. It takes
    /// the serial only between publications; while a background drain holds
    /// it, the commit waits with `stopped` rechecked every poll, and a stop
    /// refuses before any effect. Holding the serial, it publishes only while
    /// `still_due`: a drain it waited out may already have published the
    /// backlog that made it due, and then nothing is published again.
    pub(super) fn publish_committed_chain_unless<Stop>(
        &self,
        note_supersession: &dyn Fn(&DurablePhysicalRootManifest, &DurablePhysicalRootManifest),
        mut stopped: impl FnMut() -> Option<Stop>,
        still_due: impl Fn() -> bool,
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
                if !still_due() {
                    return Ok(Ok(false));
                }
                return Ok(self.publish_holding_serial(note_supersession));
            }
        }
    }

    /// The caller holds the committed-publication serial.
    fn publish_holding_serial(
        &self,
        note_supersession: &dyn Fn(&DurablePhysicalRootManifest, &DurablePhysicalRootManifest),
    ) -> Result<bool, CommittedPublicationFailure> {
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
        match self.publish_taken_chain(note_supersession, chain) {
            Ok(()) => Ok(true),
            Err(failure) => {
                if let Some(runtime) = self.runtime.upgrade() {
                    runtime.health.revoke();
                }
                Err(failure)
            }
        }
    }

    fn publish_taken_chain(
        &self,
        note_supersession: &dyn Fn(&DurablePhysicalRootManifest, &DurablePhysicalRootManifest),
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
            crate::physical_runtime::durability::PhysicalRootNamespaceDurabilityEvidence::Published {
                group: published.group,
                source_generation: retained.generation(),
                current_generation: published.root.generation(),
                replacement,
                namespace_synchronization: namespace,
            };
        // The last root on media below the published one is its retained
        // predecessor: an unpinned intermediate root never reaches media.
        if let Err(failure) = self.materialize_published_chain(&chain, retained, evidence) {
            return Err(self.park_failed_collapse(failure, superseded));
        }
        for delta in &chain {
            // Displaced sources become retirement candidates only now that a
            // published root no longer reads them.
            let written = written
                .iter()
                .any(|root| root.generation() == delta.root.generation());
            self.root_owner.settle_published_delta(delta, written);
            if liveness
                .as_ref()
                .is_none_or(|liveness| liveness.keeps_inline_tail(&delta.source_root))
            {
                note_supersession(&delta.source_root, &delta.root);
            }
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

    /// Materializes the chain's published root as the one successor of the
    /// root on media, through the canonical successor transition.
    fn materialize_published_chain(
        &self,
        chain: &VecDeque<CommittedRootDelta>,
        retained: DurablePhysicalRootManifest,
        evidence: crate::physical_runtime::durability::PhysicalRootNamespaceDurabilityEvidence,
    ) -> Result<(), CommittedPublicationFailure> {
        const FAILED: CommittedPublicationFailure = CommittedPublicationFailure::SuccessorLineage;
        let base = self.root_owner.materialized_root();
        let mut transition = SuccessorRootTransition::from_materialized(&base);
        for delta in chain {
            transition
                .apply_delta(&delta.source_root, delta.root.clone())
                .map_err(|_| FAILED)?;
        }
        transition
            .retain_predecessor(retained)
            .map_err(|_| FAILED)?;
        self.root_owner
            .materialize_committed_chain(transition, evidence)
            .map(drop)
            .map_err(|_| FAILED)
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
}

impl RecordPublicationDirector {
    pub(in crate::physical_runtime) fn publish_committed_chain(
        &self,
    ) -> Result<bool, CommittedPublicationFailure> {
        let compaction = &self.compaction;
        self.roots.publish_committed_chain(&|before, after| {
            compaction.note_superseded_inline_generation(before, after)
        })
    }

    pub(in super::super) fn publish_committed_chain_unless<Stop>(
        &self,
        stopped: impl FnMut() -> Option<Stop>,
        still_due: impl Fn() -> bool,
    ) -> Result<Result<bool, CommittedPublicationFailure>, Stop> {
        let compaction = &self.compaction;
        self.roots.publish_committed_chain_unless(
            &|before, after| compaction.note_superseded_inline_generation(before, after),
            stopped,
            still_due,
        )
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
        let fence = self.roots.root_owner.fence_committed_installs();
        self.publish_committed_chain()?;
        Ok(fence)
    }

    /// Fully flushes every WAL byte acknowledged without a full flush.
    pub(in crate::physical_runtime) fn flush_unflushed_wal(
        &self,
    ) -> Result<(), CommittedPublicationFailure> {
        self.roots
            .wal_barrier
            .flush_unflushed_tail()
            .map_err(|_| CommittedPublicationFailure::WalFlush)
    }

    pub(in crate::physical_runtime) fn committed_backlog_bytes(&self) -> u64 {
        self.roots.root_owner.committed_chain_bytes()
    }

    pub(in crate::physical_runtime) fn delegate_committed_backlog_drain(
        &self,
    ) -> Option<crate::physical_runtime::durability::CommittedDrainDelegation> {
        self.roots.root_owner.delegate_backlog_drain()
    }
}
