//! Sealed test doors over this module's private members.
use super::*;

impl WorthQueryRetiredProductOccurrence {
    #[doc(hidden)]
    pub fn new_for_test(
        branch: worth_runtime_world::facade::ProductBranchIdentity,
        incarnation: worth_runtime_world::facade::ProductBranchIncarnation,
    ) -> Self {
        Self::new(branch, incarnation)
    }
}

impl WorthQueryProductRuntime {
    #[doc(hidden)]
    pub fn pending_owner_cleanup_for_test(&self) -> Vec<WorthQueryProductBranchOwnerCleanup> {
        Self::pending_owner_cleanup(self)
    }
}

impl WorthQueryRetiredProductOccurrence {
    #[doc(hidden)]
    pub fn branch_for_test(&self) -> &worth_runtime_world::facade::ProductBranchIdentity {
        Self::branch(self)
    }
}

impl WorthQueryProductRuntime {
    #[doc(hidden)]
    pub fn arm_owner_cleanup_after_install_for_test(
        &self,
        hook: impl Fn() + Send + Sync + 'static,
    ) -> registry::CleanupProbeForTest {
        self.owner_cleanup.arm_after_install_for_test(hook)
    }

    pub fn arm_owner_cleanup_after_component_progress_for_test(
        &self,
        hook: impl Fn() + Send + Sync + 'static,
    ) -> registry::CleanupProbeForTest {
        self.owner_cleanup
            .arm_after_component_progress_for_test(hook)
    }
}

impl WorthQueryProductRuntime {
    #[doc(hidden)]
    pub fn reserve_owner_cleanup_for_creation_for_test(
        &self,
    ) -> Result<
        WorthQueryProductBranchOwnerCleanupReservation,
        WorthQueryProductBranchOwnerCleanupCapacityExhausted,
    > {
        Self::reserve_owner_cleanup_for_creation(self)
    }
}
