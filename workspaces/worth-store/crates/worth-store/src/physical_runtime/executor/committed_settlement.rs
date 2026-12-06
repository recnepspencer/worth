//! The non-refusable settlement of work that crossed its commit point.

/// The identity of one committed settlement within its executor.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct SettlementId(u64);

impl SettlementId {
    pub const fn get(self) -> u64 {
        self.0
    }
}

/// Settlement of work that crossed its linearization point: finishing WAL
/// durability, releasing leases, retiring displaced files, closing.
///
/// Only [`super::PhysicalExecutor::cross_commit_point`] mints one, after the
/// commit effect succeeded. Fairness, shutdown and cancellation cannot refuse
/// it; only a media fault can fail its effects. Drive it to completion with
/// [`CommittedSettlement::complete`] or hand it to recovery.
#[must_use = "a CommittedSettlement must be driven to completion or handed to recovery"]
#[derive(Debug)]
pub struct CommittedSettlement {
    settlement_id: SettlementId,
    _sealed: (),
}

impl CommittedSettlement {
    pub(super) const fn mint(id: u64) -> Self {
        Self {
            settlement_id: SettlementId(id),
            _sealed: (),
        }
    }

    pub const fn id(&self) -> SettlementId {
        self.settlement_id
    }

    /// Ends the settlement once every settled effect completed.
    pub const fn complete(self) -> SettlementId {
        self.settlement_id
    }
}
