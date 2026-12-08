//! Idempotency and checkpoint limits of one durability declaration.

use super::{
    CheckpointMemoryLimit, IdempotencyRetentionGenerations, LiveIdempotencyBindingLimit,
    PendingUnresolvedMutationLimit, RetainedWalTailLimit,
};

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct PhysicalIdempotencyPolicy {
    pub(super) retention: IdempotencyRetentionGenerations,
    pub(super) pending_unresolved: PendingUnresolvedMutationLimit,
    pub(super) live_bindings: LiveIdempotencyBindingLimit,
}

impl PhysicalIdempotencyPolicy {
    pub const fn new(
        retention: IdempotencyRetentionGenerations,
        pending_unresolved: PendingUnresolvedMutationLimit,
        live_bindings: LiveIdempotencyBindingLimit,
    ) -> Self {
        Self {
            retention,
            pending_unresolved,
            live_bindings,
        }
    }

    pub const fn retention(self) -> IdempotencyRetentionGenerations {
        self.retention
    }

    pub const fn pending_unresolved_limit(self) -> PendingUnresolvedMutationLimit {
        self.pending_unresolved
    }

    pub const fn live_binding_limit(self) -> LiveIdempotencyBindingLimit {
        self.live_bindings
    }
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct PhysicalCheckpointPolicy {
    pub(super) memory: CheckpointMemoryLimit,
    pub(super) retained_wal_tail: RetainedWalTailLimit,
}

impl PhysicalCheckpointPolicy {
    pub const fn fuzzy(
        memory: CheckpointMemoryLimit,
        retained_wal_tail: RetainedWalTailLimit,
    ) -> Self {
        Self {
            memory,
            retained_wal_tail,
        }
    }

    pub const fn memory_limit(self) -> CheckpointMemoryLimit {
        self.memory
    }

    pub const fn retained_wal_tail_limit(self) -> RetainedWalTailLimit {
        self.retained_wal_tail
    }
}
