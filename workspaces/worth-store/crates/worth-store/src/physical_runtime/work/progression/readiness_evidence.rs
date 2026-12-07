//! The ticket a synchronous readiness grant issues to one physical work.
use std::num::NonZeroU64;

/// Store-issued identity of one readiness grant. Each request and each
/// revalidation of the same work receives a fresh ticket from its runtime.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct PhysicalWorkTicket(NonZeroU64);

impl PhysicalWorkTicket {
    pub(in crate::physical_runtime) const fn new(serial: NonZeroU64) -> Self {
        Self(serial)
    }

    pub const fn serial(self) -> u64 {
        self.0.get()
    }
}

/// What readiness proved about one admitted work: the ticket its runtime
/// issued for it.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(in crate::physical_runtime) struct PhysicalWorkReadinessEvidence {
    pub(in crate::physical_runtime) ticket: PhysicalWorkTicket,
}
