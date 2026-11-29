//! Test observations over the actual recovery catalog.
use super::*;

impl<D, I, E, Ctx, T> RuntimeWorldOwnerRoot<D, I, E, Ctx, T>
where
    D: Copy + Ord + std::fmt::Debug + Send + Sync + 'static,
    I: Copy + Ord + Send + Sync + 'static,
    T: Copy + Ord + Send + Sync + 'static,
{
    /// Enumerate attempt-affine inspection keys from this owner.
    pub fn recovery_handles(&self) -> Vec<ProductUnpublishedRecoveryHandle> {
        let affinity = self.state.recovery.affinity();
        self.state
            .recovery
            .identities()
            .into_iter()
            .map(|identity| ProductUnpublishedRecoveryHandle::new(identity, affinity))
            .collect()
    }

    pub fn recovery_record_count(&self) -> usize {
        self.state.recovery.installed_slots()
    }

    pub fn inspect_recovery(
        &self,
        handle: &ProductUnpublishedRecoveryHandle,
    ) -> Option<ProductUnpublishedOwnerEffects> {
        self.state
            .recovery
            .lookup_record(handle)
            .map(ProductUnpublishedOwnerEffects::from_catalog_record)
    }
}
