//! Immutable root metadata selected by the committed overlay.

use std::ops::Deref;
use std::sync::Arc;
use worth_store_physical_format::DurablePhysicalRootManifest;

use super::{PhysicalCurrentRootOwner, PhysicalCurrentRootState};

/// The reader's view of one committed root, including all its anchor heads.
/// This owns metadata only. Reading the selected records requires the
/// associated read protection lease, which prevents their reclamation.
pub(in crate::physical_runtime) struct CommittedOverlaySnapshot(DurablePhysicalRootManifest);

impl CommittedOverlaySnapshot {
    pub(in crate::physical_runtime) fn manifest(&self) -> &DurablePhysicalRootManifest {
        &self.0
    }
}

impl Deref for CommittedOverlaySnapshot {
    type Target = DurablePhysicalRootManifest;

    fn deref(&self) -> &Self::Target {
        self.manifest()
    }
}

impl From<DurablePhysicalRootManifest> for CommittedOverlaySnapshot {
    fn from(root: DurablePhysicalRootManifest) -> Self {
        Self(root)
    }
}

impl PhysicalCurrentRootOwner {
    /// A lock-free metadata observation. It grants no read or reclaim lease.
    pub(in crate::physical_runtime) fn committed_snapshot(&self) -> Arc<CommittedOverlaySnapshot> {
        self.committed_snapshot.load_full()
    }
}

impl PhysicalCurrentRootState {
    /// Publish the selected root and every anchor in a single store, after
    /// its WAL barrier and after its delta becomes part of the overlay.
    pub(super) fn publish_committed_snapshot(&self) {
        self.committed_snapshot
            .store(Arc::new(self.current_root.clone().into()));
    }
}
