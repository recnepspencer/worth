//! Narrow root captures delegated to the Store publication owner.

use worth_store_physical_format::{DurableFreeSpaceManifestHeader, DurablePhysicalRootManifest};

use super::RecordPublicationDirector;
use crate::physical_runtime::durability::CommittedRoot;
use std::sync::Arc;

impl RecordPublicationDirector {
    pub(in crate::physical_runtime) fn scrub_wal_port(
        &self,
    ) -> &crate::physical_runtime::durability::PhysicalWalAppendPort {
        &self.wal
    }

    pub(in crate::physical_runtime) fn capture_scrub_root(
        &self,
    ) -> Result<
        (
            u64,
            crate::physical_runtime::stability::PhysicalRootReadLease,
        ),
        crate::physical_runtime::PhysicalReadProtectionDenial,
    > {
        self.root_owner.capture_scrub_root()
    }

    pub(in crate::physical_runtime) fn capture_recovery_retained_root(
        &self,
    ) -> Result<
        Option<(
            DurablePhysicalRootManifest,
            crate::physical_runtime::stability::PhysicalRootReadLease,
        )>,
        crate::physical_runtime::PhysicalReadProtectionDenial,
    > {
        self.root_owner.capture_recovery_retained_root()
    }

    /// Observes the selected root's immutable metadata without pinning it.
    pub(in crate::physical_runtime) fn committed_snapshot(&self) -> Arc<CommittedRoot> {
        self.root_owner.committed_snapshot()
    }

    pub(in crate::physical_runtime) fn current_root(&self) -> DurablePhysicalRootManifest {
        self.root_owner.snapshot().0
    }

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
        self.root_owner.try_capture_read_root(request)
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
        self.root_owner.capture_read_root()
    }

    pub(in crate::physical_runtime) fn pin_current_root(
        &self,
        parent: Option<crate::pin_table::RootPinId>,
        policy: crate::pin_table::RootPinDropPolicy,
        payload: Vec<u8>,
    ) -> Result<
        (crate::pin_table::RootPinId, DurablePhysicalRootManifest),
        crate::pin_table::RootPinDenial,
    > {
        self.root_owner.pin_current_root(parent, policy, payload)
    }

    pub(in crate::physical_runtime) fn capture_released_drop_source(
        &self,
        attempt: &crate::physical_runtime::durability::PhysicalReclaimAttempt,
    ) -> Result<
        (
            DurablePhysicalRootManifest,
            crate::physical_runtime::stability::PhysicalRootReadLease,
            DurableFreeSpaceManifestHeader,
        ),
        crate::physical_runtime::durability::ReleasedDropSourceCaptureDenial,
    > {
        self.root_owner.capture_released_drop_source(attempt)
    }

    pub(in crate::physical_runtime) fn capture_selected_released_drop_candidate(
        &self,
        attempt: &crate::physical_runtime::durability::PhysicalReclaimAttempt,
        completed: &crate::physical_runtime::CompletedPhysicalMutation,
    ) -> Result<
        (
            DurablePhysicalRootManifest,
            crate::physical_runtime::stability::PhysicalRootReadLease,
        ),
        crate::physical_runtime::durability::ReleasedDropSourceCaptureDenial,
    > {
        self.root_owner
            .capture_selected_released_drop_candidate(attempt, completed)
    }

    pub(in crate::physical_runtime) fn capture_blob_inspection(
        &self,
        session: crate::physical_runtime::BlobSessionId,
    ) -> Result<
        (
            DurablePhysicalRootManifest,
            crate::physical_runtime::stability::PhysicalRootReadLease,
            crate::physical_runtime::durability::PhysicalBlobSessionClaim,
        ),
        crate::physical_runtime::durability::PhysicalBlobSessionClaimDenial,
    > {
        self.root_owner.capture_blob_inspection(session)
    }
}

impl RecordPublicationDirector {
    #[cfg(any(test, feature = "certification-test-authority"))]
    pub(in crate::physical_runtime) fn pause_next_root_capture(
        &self,
        stage: crate::physical_runtime::durability::CertificationReadRootCaptureStage,
    ) -> crate::physical_runtime::durability::CertificationReadRootCapturePauseGate {
        self.root_owner.pause_next_capture_for_certification(stage)
    }
}
