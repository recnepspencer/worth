use worth_store_physical_format::DurablePhysicalRootManifest;

#[cfg(any(test, feature = "certification-test-authority"))]
use super::CertificationReadRootCaptureStage;
use super::PhysicalCurrentRootOwner;
use crate::physical_runtime::durability::{CommittedInstallFence, CommittedRoot, MaterializedRoot};
use std::sync::Arc;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(in crate::physical_runtime) enum ReleasedDropSourceCaptureDenial {
    ReclaimFenceMismatch,
    RootFreeSpaceMismatch,
    ReadProtection(crate::physical_runtime::PhysicalReadProtectionDenial),
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(in crate::physical_runtime) enum MaterializedRootCaptureDenial {
    /// A WAL-first delta is still unpublished: the committed root is not on
    /// media, so nothing that reads media in its place may start.
    CommittedRootUnpublished,
    ReadProtection(crate::physical_runtime::PhysicalReadProtectionDenial),
}

impl PhysicalCurrentRootOwner {
    /// Pins the root that actually has a persisted record tree, even while
    /// newer committed bytes are still represented by the WAL.
    pub(in crate::physical_runtime) fn capture_scrub_root(
        &self,
    ) -> Result<
        (
            u64,
            crate::physical_runtime::stability::PhysicalRootReadLease,
        ),
        crate::physical_runtime::PhysicalReadProtectionDenial,
    > {
        let state = self.lock_publication_state();
        if self.lock_reclaim().is_some() {
            return Err(crate::physical_runtime::PhysicalReadProtectionDenial::ReclaimFenced);
        }
        let root = state.durable_root.manifest();
        let lease = self.read_protection.capture(root)?;
        Ok((root.generation(), lease))
    }

    /// Captures the recovery-retained predecessor under the current-root lock.
    /// C.10 registers its lease before the root can be displaced or retired.
    pub(in crate::physical_runtime) fn capture_recovery_retained_root(
        &self,
    ) -> Result<
        Option<(
            DurablePhysicalRootManifest,
            crate::physical_runtime::stability::PhysicalRootReadLease,
        )>,
        crate::physical_runtime::PhysicalReadProtectionDenial,
    > {
        let state = self.lock_publication_state();
        let Some(previous) = state.previous_root.as_ref() else {
            return Ok(None);
        };
        let root = previous.manifest().clone();
        let lease = self.read_protection.capture(&root)?;
        Ok(Some((root, lease)))
    }

    /// A selected drop's own candidate root may be inspected while its reclaim
    /// fence remains held. Ordinary readers still cannot capture through it.
    pub(in crate::physical_runtime) fn capture_selected_released_drop_candidate(
        &self,
        attempt: &super::PhysicalReclaimAttempt,
        completed: &crate::physical_runtime::CompletedPhysicalMutation,
    ) -> Result<
        (
            DurablePhysicalRootManifest,
            crate::physical_runtime::stability::PhysicalRootReadLease,
        ),
        ReleasedDropSourceCaptureDenial,
    > {
        let state = self.lock_publication_state();
        let fence = self.lock_reclaim();
        let current = &state.current_root;
        if !fence.as_ref().is_some_and(|active| {
            active.matches_attempt(attempt.bytes())
                && active.is_selected_drop_mutation(completed.mutation_identity())
                && active.selected_root_cell() == current.root_cell()
        }) || completed.completed_breadth().current_root_generation() != current.generation()
        {
            return Err(ReleasedDropSourceCaptureDenial::ReclaimFenceMismatch);
        }
        let root = current.clone();
        let protection = self
            .read_protection
            .capture(&root)
            .map_err(ReleasedDropSourceCaptureDenial::ReadProtection)?;
        Ok((root, protection))
    }

    /// The immediate post-reservation, pre-drop source is captured under the
    /// same publication/reclaim lock pair as the selected reclaim fence.
    pub(in crate::physical_runtime) fn capture_released_drop_source(
        &self,
        attempt: &super::PhysicalReclaimAttempt,
    ) -> Result<
        (
            DurablePhysicalRootManifest,
            crate::physical_runtime::stability::PhysicalRootReadLease,
            worth_store_physical_format::DurableFreeSpaceManifestHeader,
        ),
        ReleasedDropSourceCaptureDenial,
    > {
        let state = self.lock_publication_state();
        let fence = self.lock_reclaim();
        if !fence.as_ref().is_some_and(|fence| {
            fence.matches_attempt(attempt.bytes())
                && fence.is_reservation_published_payload_drop()
                && fence.expected_root == state.current_root.root_cell()
        }) {
            return Err(ReleasedDropSourceCaptureDenial::ReclaimFenceMismatch);
        }
        if state.free_space.generation() != state.current_root.generation()
            || state.free_space.tree_identity() != state.current_root.tree_identity()
        {
            return Err(ReleasedDropSourceCaptureDenial::RootFreeSpaceMismatch);
        }
        let root = state.current_root.clone();
        let free = state.free_space.clone();
        let protection = self
            .read_protection
            .capture(&root)
            .map_err(ReleasedDropSourceCaptureDenial::ReadProtection)?;
        Ok((root, protection, free))
    }

    /// Captures and protects the materialized root while `_fence` keeps
    /// WAL-first installs out. Refused while any committed delta is
    /// unpublished: the caller publishes the chain under the fence first.
    pub(in crate::physical_runtime) fn capture_materialized_root(
        &self,
        _fence: &CommittedInstallFence,
    ) -> Result<
        (
            MaterializedRoot,
            crate::physical_runtime::stability::PhysicalRootReadLease,
        ),
        MaterializedRootCaptureDenial,
    > {
        let state = self.lock_publication_state();
        if self.lock_reclaim().is_some() {
            return Err(MaterializedRootCaptureDenial::ReadProtection(
                crate::physical_runtime::PhysicalReadProtectionDenial::ReclaimFenced,
            ));
        }
        let root = state
            .materialized_current()
            .map_err(|_| MaterializedRootCaptureDenial::CommittedRootUnpublished)?
            .clone();
        let lease = self
            .read_protection
            .capture(root.manifest())
            .map_err(MaterializedRootCaptureDenial::ReadProtection)?;
        Ok((root, lease))
    }

    /// One attempt under the same current-root -> reclaim -> registration
    /// order as ordinary capture. No I/O, reserve, retry or accepted-lease
    /// Drop. Only the current-root lock is attempted: the reclaim fence is a
    /// leaf whose holders take no other lock and perform no I/O while holding
    /// it, so once the current-root lock is held its wait is bounded by a
    /// state transition and the fence is acquired as ordinary capture does.
    pub(in crate::physical_runtime) fn try_capture_read_root(
        &self,
        request: &worth_execution::ExecutionRequest<'_, '_>,
    ) -> Result<
        (
            Arc<CommittedRoot>,
            crate::physical_runtime::stability::PhysicalRootReadLease,
        ),
        crate::physical_runtime::PhysicalCheckpointReadProtectionDenial,
    > {
        use crate::physical_runtime::PhysicalCheckpointReadProtectionDenial as Failure;
        request.check_live().map_err(Failure::Request)?;
        let _state = match self.state.try_lock() {
            Ok(state) => state,
            Err(std::sync::TryLockError::Poisoned(error)) => error.into_inner(),
            Err(std::sync::TryLockError::WouldBlock) => return Err(Failure::Busy),
        };
        if self.lock_reclaim().is_some() {
            return Err(Failure::Protection(
                crate::physical_runtime::PhysicalReadProtectionDenial::ReclaimFenced,
            ));
        }
        let root = self.committed_snapshot();
        let lease = self.read_protection.try_capture(&root, request)?;
        Ok((root, lease))
    }

    pub(in crate::physical_runtime) fn capture_read_root(
        &self,
    ) -> Result<
        (
            Arc<CommittedRoot>,
            crate::physical_runtime::stability::PhysicalRootReadLease,
        ),
        crate::physical_runtime::PhysicalReadProtectionDenial,
    > {
        #[cfg(any(test, feature = "certification-test-authority"))]
        self.pause_capture_at(CertificationReadRootCaptureStage::BeforeRootLock);
        let _state = self.lock_publication_state();
        if self.lock_reclaim().is_some() {
            return Err(crate::physical_runtime::PhysicalReadProtectionDenial::ReclaimFenced);
        }
        let root = self.committed_snapshot();
        #[cfg(any(test, feature = "certification-test-authority"))]
        self.pause_capture_at(
            CertificationReadRootCaptureStage::AfterObservationBeforeRegistration,
        );
        let lease = self.read_protection.capture(&root)?;
        Ok((root, lease))
    }
}
