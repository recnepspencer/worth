//! The non-refusable settlement of work that crossed its commit point.

/// Settlement of work that crossed its linearization point: finishing WAL
/// durability, releasing leases, retiring displaced files, closing.
///
/// Only [`super::AdmittedEffect::cross_commit_point`] mints one, once the
/// commit effect that admitted effect guarded succeeded. Fairness, shutdown
/// and cancellation cannot refuse it: its permit comes from
/// [`super::IoPermitGate::acquire_settlement_priority`]. Drive it to
/// completion with [`CommittedSettlement::complete`].
#[must_use = "a CommittedSettlement must be driven to completion"]
#[derive(Debug)]
pub struct CommittedSettlement {
    _sealed: (),
}

impl CommittedSettlement {
    pub(super) const fn mint() -> Self {
        Self { _sealed: () }
    }

    /// Ends the settlement once every settled effect completed.
    pub const fn complete(self) {
        let Self { _sealed: () } = self;
    }
}
