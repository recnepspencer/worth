use super::super::PhysicalDeadlineSpan;

use super::PhysicalMutationIdempotencyKey;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct PhysicalMutationDeadline(PhysicalDeadlineSpan);

impl PhysicalMutationDeadline {
    pub fn after_milliseconds(milliseconds: u64) -> Option<Self> {
        PhysicalDeadlineSpan::milliseconds(milliseconds).map(Self)
    }

    pub const fn at(deadline: PhysicalDeadlineSpan) -> Self {
        Self(deadline)
    }

    /// The deadline's span. The accessor keeps its established name for the
    /// publication callers that read it.
    pub const fn signal_deadline(self) -> PhysicalDeadlineSpan {
        self.0
    }
}

#[cfg(test)]
mod tests {
    use super::PhysicalMutationDeadline;

    #[test]
    fn millisecond_deadline_rejects_zero_and_preserves_positive_duration() {
        assert_eq!(PhysicalMutationDeadline::after_milliseconds(0), None);
        assert_eq!(
            PhysicalMutationDeadline::after_milliseconds(1_000)
                .unwrap()
                .signal_deadline()
                .get(),
            1_000
        );
    }
}

/// How strongly a Store acknowledges one foreground physical commit.
///
/// Every policy writes the commit's WAL frame before acknowledging it and
/// publishes copy-on-write roots only at checkpoint with full flushes; the
/// policies differ only in the WAL barrier the acknowledgement waits for.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub enum StoreCommitDurability {
    /// Every commit waits for a full WAL flush.
    #[default]
    StrictFullSync,
    /// Every commit waits for a WAL ordering barrier. Where the platform has
    /// no barrier weaker than a full flush the barrier is a full flush.
    BarrierSync,
    /// Commits wait only for the WAL write; every `interval`-th commit and
    /// every checkpoint waits for a full WAL flush.
    CheckpointSync { interval: std::num::NonZeroU64 },
}

/// A request can raise the Store's configured WAL barrier for a new write.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, PartialOrd, Ord)]
pub(in crate::physical_runtime) enum WalCommitRequirement {
    #[default]
    StoreDefault,
    FullSync,
}

/// The crash class one acknowledged commit survives, reported exactly.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
pub enum AchievedDurability {
    /// Survives a process crash; the WAL write is still in the OS cache.
    ProcessCrashDurable,
    /// Survives an OS crash or power loss as a prefix: later commits are
    /// never recovered without earlier ones, but a recent suffix may be lost.
    OrderedCrashDurable,
    /// Survives power loss: the WAL frame was fully flushed.
    PowerLossDurable,
}

/// Every request asks for the Store's declared [`StoreCommitDurability`];
/// the acknowledgement reports the [`AchievedDurability`] it reached.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(in crate::physical_runtime) enum PhysicalMutationDurabilityRequest {
    StoreCommitDurability,
}

/// Caller request for one physical mutation acknowledged at the Store's
/// declared commit durability.
///
/// Deadline is derived Signal lifecycle input and is deliberately absent from
/// canonical request equivalence. The complete idempotency key remains a
/// separate exact-retry identity.
#[derive(Debug)]
pub struct PhysicalMutationRequest {
    idempotency: PhysicalMutationIdempotencyKey,
    deadline: PhysicalMutationDeadline,
    durability: PhysicalMutationDurabilityRequest,
    interruption: Option<std::sync::Arc<worth_execution::ExecutionInterruptionView>>,
}

impl PhysicalMutationRequest {
    pub const fn platform_durable(
        idempotency: PhysicalMutationIdempotencyKey,
        deadline: PhysicalMutationDeadline,
    ) -> Self {
        Self {
            idempotency,
            deadline,
            durability: PhysicalMutationDurabilityRequest::StoreCommitDurability,
            interruption: None,
        }
    }

    pub fn with_interruption_view(
        mut self,
        view: worth_execution::ExecutionInterruptionView,
    ) -> Self {
        self.interruption = Some(std::sync::Arc::new(view));
        self
    }
    pub(in crate::physical_runtime) fn with_shared_interruption(
        mut self,
        view: Option<std::sync::Arc<worth_execution::ExecutionInterruptionView>>,
    ) -> Self {
        self.interruption = view;
        self
    }

    pub const fn idempotency_key(&self) -> &PhysicalMutationIdempotencyKey {
        &self.idempotency
    }

    pub const fn deadline(&self) -> PhysicalMutationDeadline {
        self.deadline
    }

    pub(in crate::physical_runtime) fn into_parts(
        self,
    ) -> (
        PhysicalMutationIdempotencyKey,
        PhysicalMutationDeadline,
        PhysicalMutationDurabilityRequest,
        Option<std::sync::Arc<worth_execution::ExecutionInterruptionView>>,
    ) {
        (
            self.idempotency,
            self.deadline,
            self.durability,
            self.interruption,
        )
    }
}
