use std::sync::Weak;

use super::PhysicalStoreWorkRuntime;

/// The right to report that bytes a read returned failed to project.
///
/// A projection failure means the media holds bytes the Store cannot trust,
/// so consuming the capability revokes serving health for the instance it was
/// bound to. A capability outliving its runtime has nothing left to revoke.
#[derive(Debug)]
pub(in crate::physical_runtime) struct PhysicalProjectionFailureCapability {
    runtime: Weak<PhysicalStoreWorkRuntime>,
}

impl PhysicalProjectionFailureCapability {
    pub(super) const fn bind(runtime: Weak<PhysicalStoreWorkRuntime>) -> Self {
        Self { runtime }
    }

    pub(in crate::physical_runtime) fn consume(self) {
        if let Some(runtime) = self.runtime.upgrade() {
            runtime.health.revoke();
        }
    }
}
