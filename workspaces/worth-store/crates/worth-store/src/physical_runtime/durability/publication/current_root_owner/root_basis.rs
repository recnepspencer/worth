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

    pub(in crate::physical_runtime) fn record_anchors(
        &self,
    ) -> std::sync::Arc<worth_store_physical_format::RecordAnchorTable> {
        self.record_anchor_snapshot.load_full()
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
