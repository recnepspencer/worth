use std::ops::Deref;

use super::OperationAllocationGrant;
use crate::physical_runtime::cache::staging::PhysicalOperationAllocationScope;

/// Pool-issued allocation authority for maintenance work.
#[derive(Debug)]
pub struct MaintenanceAllocationGrant {
    operation: OperationAllocationGrant,
}

impl MaintenanceAllocationGrant {
    pub(in crate::physical_runtime::cache::staging) fn from_reserved(
        owner: std::sync::Arc<super::super::pool::PoolInner>,
        bytes: u64,
    ) -> Self {
        Self {
            operation: OperationAllocationGrant {
                armed: true,
                owner,
                scope: PhysicalOperationAllocationScope::Maintenance,
                bytes,
                active_use_bytes: std::sync::atomic::AtomicU64::new(0),
            },
        }
    }

    pub(crate) fn into_operation(self) -> OperationAllocationGrant {
        self.operation
    }
}

impl Deref for MaintenanceAllocationGrant {
    type Target = OperationAllocationGrant;

    fn deref(&self) -> &Self::Target {
        &self.operation
    }
}
