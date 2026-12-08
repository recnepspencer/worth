use worth_store_physical_format::store_namespace::StableStoreIdentity;

use super::super::{
    PhysicalOperationAllocationScope, PhysicalResidencyDimension, PhysicalResidencyIncarnation,
};

/// The owner of the ceiling that produced a residency refusal.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ResidencyLimitAuthority {
    RecoveryProfileCeiling,
    ScopedReservationCeiling,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct PhysicalResidencyPressureDenial {
    store: StableStoreIdentity,
    pool: PhysicalResidencyIncarnation,
    dimension: PhysicalResidencyDimension,
    scope: PhysicalOperationAllocationScope,
    requested: u64,
    current: u64,
    limit: u64,
    authority: ResidencyLimitAuthority,
}

pub(in crate::physical_runtime::cache::staging) struct PhysicalResidencyPressureDemand {
    pub(in crate::physical_runtime::cache::staging) dimension: PhysicalResidencyDimension,
    pub(in crate::physical_runtime::cache::staging) scope: PhysicalOperationAllocationScope,
    pub(in crate::physical_runtime::cache::staging) requested: u64,
    pub(in crate::physical_runtime::cache::staging) current: u64,
    pub(in crate::physical_runtime::cache::staging) limit: u64,
    pub(in crate::physical_runtime::cache::staging) authority: ResidencyLimitAuthority,
}

impl PhysicalResidencyPressureDenial {
    pub(in crate::physical_runtime::cache::staging) const fn new(
        store: StableStoreIdentity,
        pool: PhysicalResidencyIncarnation,
        demand: PhysicalResidencyPressureDemand,
    ) -> Self {
        Self {
            store,
            pool,
            dimension: demand.dimension,
            scope: demand.scope,
            requested: demand.requested,
            current: demand.current,
            limit: demand.limit,
            authority: demand.authority,
        }
    }

    pub const fn store(self) -> StableStoreIdentity {
        self.store
    }

    pub const fn pool(self) -> PhysicalResidencyIncarnation {
        self.pool
    }

    pub const fn dimension(self) -> PhysicalResidencyDimension {
        self.dimension
    }

    pub const fn scope(self) -> PhysicalOperationAllocationScope {
        self.scope
    }

    pub const fn requested(self) -> u64 {
        self.requested
    }

    pub const fn current(self) -> u64 {
        self.current
    }

    pub const fn limit(self) -> u64 {
        self.limit
    }

    pub const fn authority(self) -> ResidencyLimitAuthority {
        self.authority
    }

    pub const fn effect_may_have_started(self) -> bool {
        false
    }
}
