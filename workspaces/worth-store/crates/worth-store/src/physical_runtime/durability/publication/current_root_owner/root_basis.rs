use worth_store_physical_format::{DurableFreeSpaceManifestHeader, DurablePhysicalRootManifest};

use super::PhysicalCurrentRootOwner;

impl PhysicalCurrentRootOwner {
    pub(in crate::physical_runtime) fn snapshot(
        &self,
    ) -> (DurablePhysicalRootManifest, DurableFreeSpaceManifestHeader) {
        let state = self.lock_publication_state();
        (state.current_root.clone(), state.free_space.clone())
    }

    pub(in crate::physical_runtime) fn published_root(&self) -> DurablePhysicalRootManifest {
        self.lock_publication_state().durable_root.clone()
    }

    /// Never waits: scheduling observations retry later instead.
    pub(in crate::physical_runtime) fn try_record_anchors(
        &self,
    ) -> Option<worth_store_physical_format::RecordAnchorTable> {
        match self.state.try_lock() {
            Ok(state) => Some(state.current_root.record_anchors()),
            Err(std::sync::TryLockError::Poisoned(error)) => {
                Some(error.into_inner().current_root.record_anchors())
            }
            Err(std::sync::TryLockError::WouldBlock) => None,
        }
    }

    pub(in crate::physical_runtime) fn into_recovery_root_basis(
        self,
    ) -> crate::physical_runtime::PhysicalRecoveryRootBasis {
        let state = self.lock_publication_state();
        crate::physical_runtime::PhysicalRecoveryRootBasis::new(
            state.durable_root.clone(),
            state.previous_root.clone(),
            state.namespace_evidence,
        )
    }
}
