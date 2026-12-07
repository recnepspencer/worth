use worth_store_physical_format::DurablePhysicalRootManifest;

use crate::physical_runtime::RetainedPhysicalRoot;

/// The materialized root a clean close leaves on media, and the immediate
/// predecessor its last successor transition retained.
pub struct PhysicalRecoveryRootBasis {
    current: DurablePhysicalRootManifest,
    previous: Option<RetainedPhysicalRoot>,
}

impl PhysicalRecoveryRootBasis {
    pub(in crate::physical_runtime) const fn new(
        current: DurablePhysicalRootManifest,
        previous: Option<RetainedPhysicalRoot>,
    ) -> Self {
        Self { current, previous }
    }

    pub const fn current(&self) -> &DurablePhysicalRootManifest {
        &self.current
    }

    pub const fn previous(&self) -> Option<&RetainedPhysicalRoot> {
        self.previous.as_ref()
    }
}
