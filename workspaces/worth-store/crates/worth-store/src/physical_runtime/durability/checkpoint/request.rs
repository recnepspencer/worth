use super::super::PhysicalDeadlineSpan;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub struct PhysicalCheckpointIdempotencyKey([u8; 32]);

impl PhysicalCheckpointIdempotencyKey {
    pub const fn new(bytes: [u8; 32]) -> Self {
        Self(bytes)
    }

    pub const fn bytes(self) -> [u8; 32] {
        self.0
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct PhysicalCheckpointDeadline(PhysicalDeadlineSpan);

impl PhysicalCheckpointDeadline {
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
    use super::PhysicalCheckpointDeadline;

    #[test]
    fn millisecond_deadline_rejects_zero_and_preserves_positive_duration() {
        assert_eq!(PhysicalCheckpointDeadline::after_milliseconds(0), None);
        assert_eq!(
            PhysicalCheckpointDeadline::after_milliseconds(5_000)
                .unwrap()
                .signal_deadline()
                .get(),
            5_000
        );
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct PhysicalCheckpointRequest {
    idempotency: PhysicalCheckpointIdempotencyKey,
    deadline: PhysicalCheckpointDeadline,
}

impl PhysicalCheckpointRequest {
    pub const fn fuzzy(
        idempotency: PhysicalCheckpointIdempotencyKey,
        deadline: PhysicalCheckpointDeadline,
    ) -> Self {
        Self {
            idempotency,
            deadline,
        }
    }

    pub const fn idempotency_key(self) -> PhysicalCheckpointIdempotencyKey {
        self.idempotency
    }

    pub const fn deadline(self) -> PhysicalCheckpointDeadline {
        self.deadline
    }
}
