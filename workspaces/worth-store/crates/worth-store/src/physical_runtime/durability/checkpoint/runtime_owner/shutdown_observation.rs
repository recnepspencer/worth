//! Observations retained after the physical checkpoint runtime closes.
use super::PhysicalCheckpointShutdown;

impl PhysicalCheckpointShutdown {
    pub const fn started(self) -> u64 {
        self.started
    }

    pub const fn completed(self) -> u64 {
        self.completed
    }

    pub const fn proven_no_effect(self) -> u64 {
        self.proven_no_effect
    }

    pub const fn indeterminate(self) -> u64 {
        self.indeterminate
    }

    pub const fn worker_panics(self) -> u64 {
        self.worker_panics
    }

    pub const fn encoded_bytes(self) -> u64 {
        self.encoded_bytes
    }

    pub const fn dirty_records(self) -> u64 {
        self.dirty_records
    }

    pub const fn latest_publication(
        self,
    ) -> Option<worth_store_physical_format::PhysicalCheckpointIdentity> {
        self.latest_publication
    }

    pub const fn requires_inspection(self) -> bool {
        self.indeterminate != 0 || self.worker_panics != 0
    }
}
