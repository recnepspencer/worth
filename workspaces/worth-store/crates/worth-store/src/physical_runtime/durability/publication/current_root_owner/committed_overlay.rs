//! WAL-first commit overlay: the last root published on media
//! (`durable_root`) and the ordered chain of WAL-durable root deltas
//! committed in memory on top of it. `current_root` is the committed root.
//!
//! Readers and planners see the committed root. Reclaim, retention coverage,
//! checkpoint custody and recovery hand-off see only the durable root: a
//! displaced artifact enters retention only after a checkpoint publishes the
//! root that no longer reads it.

use std::collections::VecDeque;

mod chain;
pub(super) use chain::CommittedOverlay;

use worth_proof::NonEmpty;
use worth_store_physical_format::{DurableFreeSpaceManifestHeader, DurablePhysicalRootManifest};

use super::{PhysicalCurrentRootOwner, PhysicalCurrentRootState};
use crate::physical_runtime::durability::{
    MaterializedRoot, PhysicalRootNamespaceDurabilityEvidence, PhysicalRootPublicationIdentity,
    PhysicalRootPublicationTransition, PhysicalRootPublicationTransitionDenial,
    SuccessorRootTransition, SuccessorRootTransitionDenial,
};
use crate::physical_runtime::record_serving::{RootSelectionTail, StagedCandidateFrame};
use crate::physical_runtime::{
    PhysicalDurabilityGroupBasis, RootPublicationPhysicalMutationMember,
};

/// Serializes checkpoint publication of the chain, and keeps a WAL-first
/// install out of the window between taking the chain and compacting
/// idempotency bindings: a binding compacted as completed always names a
/// commit inside the checkpoint's root.
#[derive(Default)]
pub(in crate::physical_runtime) struct CommittedPublicationGates {
    fenced: std::sync::Mutex<bool>,
    unfenced: std::sync::Condvar,
    /// The sole publication slot. Admission and the wait predicate use this
    /// same mutex; the publisher carries only its lease during I/O.
    publishing: std::sync::Mutex<bool>,
    settled: std::sync::Condvar,
    /// One background drainer publishes the backlog off the commit path.
    drain_delegated: std::sync::atomic::AtomicBool,
}

/// Held by the one background drainer of the committed backlog. While it
/// lives, a WAL-first commit publishes the backlog itself only at the hard
/// bound; dropping it restores inline publication at the soft bound.
pub(in crate::physical_runtime) struct CommittedDrainDelegation(
    std::sync::Arc<CommittedPublicationGates>,
);

impl Drop for CommittedDrainDelegation {
    fn drop(&mut self) {
        self.0
            .drain_delegated
            .store(false, std::sync::atomic::Ordering::Release);
    }
}

/// Keeps WAL-first installs out until dropped, from any thread: a checkpoint
/// takes it before publishing the chain and drops it after compaction.
pub(in crate::physical_runtime) struct CommittedInstallFence(
    std::sync::Arc<CommittedPublicationGates>,
);

/// Holds the sole chain publication slot until all effects have settled.
pub(in crate::physical_runtime) struct CommittedPublicationSerial<'a> {
    gates: &'a CommittedPublicationGates,
}

impl Drop for CommittedPublicationSerial<'_> {
    fn drop(&mut self) {
        *lock(&self.gates.publishing) = false;
        self.gates.settled.notify_all();
    }
}

impl CommittedPublicationGates {
    fn wait_unfenced(&self) -> std::sync::MutexGuard<'_, bool> {
        let mut fenced = self
            .fenced
            .lock()
            .unwrap_or_else(|poisoned| poisoned.into_inner());
        while *fenced {
            fenced = self
                .unfenced
                .wait(fenced)
                .unwrap_or_else(|poisoned| poisoned.into_inner());
        }
        fenced
    }
}

impl Drop for CommittedInstallFence {
    fn drop(&mut self) {
        *self
            .0
            .fenced
            .lock()
            .unwrap_or_else(|poisoned| poisoned.into_inner()) = false;
        self.0.unfenced.notify_all();
    }
}

/// One WAL-durable commit applied in memory and not yet published on media.
/// `frames` are what readers of `root` reach; `tail` encodes the root's
/// selection tail, which checkpoint writes only for the root it publishes.
pub(in crate::physical_runtime) struct CommittedRootDelta {
    pub(in crate::physical_runtime) identity: PhysicalRootPublicationIdentity,
    pub(in crate::physical_runtime) group: PhysicalDurabilityGroupBasis,
    pub(in crate::physical_runtime) members: CommittedRootMembers,
    pub(in crate::physical_runtime) source_root: DurablePhysicalRootManifest,
    pub(in crate::physical_runtime) root: DurablePhysicalRootManifest,
    pub(in crate::physical_runtime) metadata_bytes: Option<u64>,
    pub(in crate::physical_runtime) allocations:
        Vec<crate::physical_runtime::record_serving::arena::UnreachedExtentAllocation>,
    pub(in crate::physical_runtime) frames: Vec<StagedCandidateFrame>,
    pub(in crate::physical_runtime) tail: RootSelectionTail,
}

pub(in crate::physical_runtime) enum CommittedRootMembers {
    Live(NonEmpty<RootPublicationPhysicalMutationMember>),
    Recovered {
        start: u64,
        end: u64,
        wal_bytes: u64,
        candidate_mutations: Vec<crate::physical_runtime::PhysicalMutationIdentity>,
        retain_history_root: bool,
        retain_source_root: bool,
    },
}

/// The committed state one WAL-first commit installs.
pub(in crate::physical_runtime) struct CommittedRootInstallation {
    pub(in crate::physical_runtime) delta: CommittedRootDelta,
    pub(in crate::physical_runtime) free_space: DurableFreeSpaceManifestHeader,
    pub(in crate::physical_runtime) transition: PhysicalRootPublicationTransition,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(in crate::physical_runtime) enum CommittedRootInstallDenial {
    SourceIsNotCommittedRoot,
    ReclaimFenced,
}

impl PhysicalCurrentRootState {
    /// Whether the committed root is the root on media: no WAL-first delta
    /// waits in the chain and none was taken by a publication that has not
    /// (or never) advanced the durable root.
    pub(super) fn committed_root_published(&self) -> bool {
        self.committed.pending_is_empty() && self.current_root == *self.durable_root.manifest()
    }

    /// The materialized root, only when no WAL-first delta is unpublished:
    /// then it is also the committed root.
    pub(super) fn materialized_current(
        &self,
    ) -> Result<&MaterializedRoot, PhysicalRootPublicationTransitionDenial> {
        if self.committed_root_published() {
            Ok(&self.durable_root)
        } else {
            Err(PhysicalRootPublicationTransitionDenial::CommittedRootUnpublished)
        }
    }

    /// Resident bytes of every unpublished delta, a taken chain included.
    pub(super) fn committed_chain_bytes(&self) -> u64 {
        self.committed.resident_bytes()
    }
}

/// Keeps a taken chain's bytes charged until its publication ends, however
/// it ends: its frames stay dirty and resident until written or parked.
pub(in crate::physical_runtime) struct TakenChainCharge<'a>(&'a PhysicalCurrentRootOwner);

impl Drop for TakenChainCharge<'_> {
    fn drop(&mut self) {
        self.0.lock_publication_state().committed.finish_take();
    }
}

impl PhysicalCurrentRootOwner {
    /// Begins the root transition of one WAL-first group over the committed
    /// root, which may already carry unpublished deltas.
    pub(in crate::physical_runtime) fn begin_committed_group(
        &self,
        identity: PhysicalRootPublicationIdentity,
        source_root: DurablePhysicalRootManifest,
    ) -> Result<PhysicalRootPublicationTransition, PhysicalRootPublicationTransitionDenial> {
        let state = self.lock_publication_state();
        if self.lock_reclaim().is_some() {
            return Err(PhysicalRootPublicationTransitionDenial::ReclaimFenced);
        }
        self.transition
            .begin_over_committed(identity, &state.current_root, source_root)
    }

    /// Installs one WAL-first commit: the committed root advances and the
    /// delta joins the unpublished chain. The durable root is untouched.
    pub(in crate::physical_runtime) fn install_committed_root(
        &self,
        installation: CommittedRootInstallation,
    ) -> Result<(), (CommittedRootInstallation, CommittedRootInstallDenial)> {
        let _unfenced = self.committed_gates.wait_unfenced();
        let mut state = self.lock_publication_state();
        if self.lock_reclaim().is_some() {
            return Err((installation, CommittedRootInstallDenial::ReclaimFenced));
        }
        if installation.delta.source_root != state.current_root {
            return Err((
                installation,
                CommittedRootInstallDenial::SourceIsNotCommittedRoot,
            ));
        }
        let CommittedRootInstallation {
            delta,
            free_space,
            transition,
        } = installation;
        state.select_committed(delta.root.clone(), free_space);
        state.committed.push(delta);
        state.publish_committed_snapshot();
        drop(state);
        transition.release();
        Ok(())
    }

    /// Takes every unpublished delta, oldest first, for one checkpoint
    /// publication. Returns `Ok(None)` when the committed root is already on
    /// media, `Ok(Some(chain))` when the chain builds directly on the durable
    /// root, or `Err(())` when an earlier collapse stopped after taking its
    /// chain (even if another delta later installed above it). The chain's
    /// bytes stay charged while the returned charge lives.
    pub(in crate::physical_runtime) fn take_committed_chain(
        &self,
    ) -> Result<Option<(VecDeque<CommittedRootDelta>, TakenChainCharge<'_>)>, ()> {
        let mut state = self.lock_publication_state();
        match state.committed.pending_front() {
            None if state.current_root == *state.durable_root.manifest() => Ok(None),
            Some(first) if first.source_root == *state.durable_root.manifest() => {
                Ok(Some((state.committed.take(), TakenChainCharge(self))))
            }
            _ => Err(()),
        }
    }

    /// Returns a taken chain none of whose frames was written, ahead of any
    /// delta installed since it was taken (each such delta builds on it).
    pub(in crate::physical_runtime) fn restore_committed_chain(
        &self,
        chain: VecDeque<CommittedRootDelta>,
    ) {
        self.lock_publication_state().committed.restore(chain);
    }

    /// The root on media, the base every successor transition starts from.
    pub(in crate::physical_runtime) fn materialized_root(&self) -> MaterializedRoot {
        self.lock_publication_state().durable_root.clone()
    }

    /// Materializes a taken chain's successor: its last root is now on
    /// media, synchronized as `evidence` names. The committed root, which may
    /// already carry deltas installed since the take, is untouched.
    pub(in crate::physical_runtime) fn materialize_committed_chain(
        &self,
        transition: SuccessorRootTransition,
        evidence: PhysicalRootNamespaceDurabilityEvidence,
    ) -> Result<MaterializedRoot, SuccessorRootTransitionDenial> {
        let mut state = self.lock_publication_state();
        state.committed.finish_take();
        state.materialize_and_publish(
            transition,
            super::successor_publication::SuccessorPublication::MaterializeCommittedPrefix,
            evidence,
        )
    }

    /// Held across chain publication and checkpoint capture: no WAL-first
    /// commit installs while the fence lives.
    pub(in crate::physical_runtime) fn fence_committed_installs(&self) -> CommittedInstallFence {
        let mut fenced = self.committed_gates.wait_unfenced();
        *fenced = true;
        drop(fenced);
        CommittedInstallFence(std::sync::Arc::clone(&self.committed_gates))
    }

    /// The single background drain delegation; `None` while one is held.
    pub(in crate::physical_runtime) fn delegate_backlog_drain(
        &self,
    ) -> Option<CommittedDrainDelegation> {
        use std::sync::atomic::Ordering;
        self.committed_gates
            .drain_delegated
            .compare_exchange(false, true, Ordering::AcqRel, Ordering::Acquire)
            .ok()?;
        Some(CommittedDrainDelegation(std::sync::Arc::clone(
            &self.committed_gates,
        )))
    }

    pub(in crate::physical_runtime) fn backlog_drain_delegated(&self) -> bool {
        self.committed_gates
            .drain_delegated
            .load(std::sync::atomic::Ordering::Acquire)
    }

    pub(in crate::physical_runtime) fn lock_committed_publication(
        &self,
    ) -> CommittedPublicationSerial<'_> {
        let gates = &*self.committed_gates;
        let mut publishing = gates
            .settled
            .wait_while(lock(&gates.publishing), |publishing| *publishing)
            .unwrap_or_else(std::sync::PoisonError::into_inner);
        *publishing = true;
        CommittedPublicationSerial { gates }
    }

    /// Waits up to one caller-stop polling interval to claim the same slot
    /// used by a checkpoint. A busy slot and its wake share one predicate.
    pub(in crate::physical_runtime) fn claim_committed_publication_within(
        &self,
        poll: std::time::Duration,
    ) -> Option<CommittedPublicationSerial<'_>> {
        let gates = &*self.committed_gates;
        let (mut publishing, _) = gates
            .settled
            .wait_timeout_while(lock(&gates.publishing), poll, |publishing| *publishing)
            .unwrap_or_else(std::sync::PoisonError::into_inner);
        if *publishing {
            return None;
        }
        *publishing = true;
        Some(CommittedPublicationSerial { gates })
    }

    /// Settles a published delta's WAL reservation, candidate growth and
    /// displaced sources, exactly as a per-commit publication used to. A
    /// delta whose root checkpoint did not write (`written` false) retains
    /// no metadata of its own, as reopen reconstructs it.
    pub(in crate::physical_runtime) fn settle_published_delta(
        &self,
        delta: &CommittedRootDelta,
        written: bool,
    ) {
        let metadata = if written {
            delta.metadata_bytes
        } else {
            Some(0)
        };
        // The root is published whatever the reservation ledger says; an
        // unsettled reservation stays charged rather than hiding garbage.
        match &delta.members {
            CommittedRootMembers::Live(members) => {
                let members = members.as_slice();
                let _ = self.publication.settle_published_members(members, metadata);
                self.settle_completed_candidate_growth(members);
            }
            CommittedRootMembers::Recovered {
                start,
                end,
                wal_bytes,
                candidate_mutations,
                ..
            } => {
                if let Some(metadata) = metadata {
                    let _ = self
                        .publication
                        .settle_exact_group(*start, *end, *wal_bytes, metadata);
                }
                for mutation in candidate_mutations {
                    self.settle_candidate_growth(*mutation);
                }
            }
        }
    }

    /// Whether any unpublished deltas remain resident (waiting or taken by a
    /// publication in flight), alongside their total resident bytes.
    pub(in crate::physical_runtime) fn committed_backlog_state(&self) -> (bool, u64) {
        let state = self.lock_publication_state();
        let has_backlog = state.committed.has_backlog();
        (has_backlog, state.committed_chain_bytes())
    }

    /// Bytes held resident by unpublished deltas (the checkpoint backlog),
    /// a chain taken by a publication in flight included.
    pub(in crate::physical_runtime) fn committed_chain_bytes(&self) -> u64 {
        self.lock_publication_state().committed_chain_bytes()
    }
}

fn lock(mutex: &std::sync::Mutex<bool>) -> std::sync::MutexGuard<'_, bool> {
    mutex
        .lock()
        .unwrap_or_else(std::sync::PoisonError::into_inner)
}
