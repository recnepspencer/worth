use crate::physical_runtime::{
    record_serving::{AccessLaneClassification, RebuildReadShape},
    PhysicalBackgroundFamily,
};

use super::CanonicalRecordReadPort;

impl CanonicalRecordReadPort {
    pub(in crate::physical_runtime::record_serving) fn for_rebuild(
        mut self,
        shape: RebuildReadShape,
    ) -> Self {
        self.rebuild = Some(shape);
        self.diagnostic_scrub = false;
        self
    }

    pub(in crate::physical_runtime::record_serving) fn for_ordinary(mut self) -> Self {
        self.rebuild = None;
        self.diagnostic_scrub = false;
        self
    }

    pub(in crate::physical_runtime::record_serving) fn read_allocation_scope(
        &self,
    ) -> crate::physical_runtime::cache::staging::PhysicalOperationAllocationScope {
        if self.diagnostic_scrub {
            crate::physical_runtime::cache::staging::PhysicalOperationAllocationScope::Scrub
        } else if self.rebuild.is_some() {
            crate::physical_runtime::cache::staging::PhysicalOperationAllocationScope::Maintenance
        } else {
            crate::physical_runtime::cache::staging::PhysicalOperationAllocationScope::ForegroundRead
        }
    }

    /// The background family of this port's reads, if they are background
    /// work: a rebuild walk under its maintenance lane, or diagnostic scrub.
    pub(super) fn background_family(&self) -> Option<PhysicalBackgroundFamily> {
        match self.rebuild.map(|shape| shape.contract().lane()) {
            Some(AccessLaneClassification::Maintenance) => Some(PhysicalBackgroundFamily::Rebuild),
            None if self.diagnostic_scrub => Some(PhysicalBackgroundFamily::Scrub),
            None => None,
        }
    }
}
