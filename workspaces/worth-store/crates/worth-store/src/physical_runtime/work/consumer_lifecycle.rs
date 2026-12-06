//! The consumer-facing handle of one ready physical work and its cancellation.
use super::{PhysicalSignalAspectBindingDigest, PhysicalWorkIdentity, PhysicalWorkTicket};

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct PhysicalWorkConsumerHandle {
    identity: PhysicalWorkIdentity,
    ticket: PhysicalWorkTicket,
    route: PhysicalSignalAspectBindingDigest,
}

/// What a cancellation left owed: nothing, when it landed before dispatch,
/// or a settlement that continues to completion.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum PhysicalEffectObligation {
    NotDispatched,
    SettlementContinues,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum PhysicalWorkCancellationFailure {
    RuntimeReleased,
}

impl PhysicalWorkConsumerHandle {
    pub(in crate::physical_runtime) const fn new(
        identity: PhysicalWorkIdentity,
        ticket: PhysicalWorkTicket,
        route: PhysicalSignalAspectBindingDigest,
    ) -> Self {
        Self {
            identity,
            ticket,
            route,
        }
    }

    pub const fn identity(self) -> PhysicalWorkIdentity {
        self.identity
    }

    pub const fn ticket(self) -> PhysicalWorkTicket {
        self.ticket
    }
}
