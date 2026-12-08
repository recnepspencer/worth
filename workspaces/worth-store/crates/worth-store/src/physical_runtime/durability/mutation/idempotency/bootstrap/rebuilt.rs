use super::*;

impl RebuiltPhysicalMutationIdempotency {
    pub(in crate::physical_runtime) fn into_owner(
        self,
    ) -> Arc<PhysicalMutationIdempotencyRuntimeOwner> {
        self.owner
    }

    pub(in crate::physical_runtime) const fn checkpoint_counters(
        &self,
    ) -> PhysicalBindingCompactionReopenCounters {
        self.checkpoint
    }

    pub(in crate::physical_runtime) const fn wal_members_read(&self) -> u64 {
        self.wal_members_read
    }
}
