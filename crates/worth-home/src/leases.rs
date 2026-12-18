use super::Home;
use std::time::Duration;
use worth_id::EntityId;
use worth_relational::{Error, LeaseGrant, SnapshotPin, SystemCluster, Tx};
use worth_value::Timestamp;

/// Only independent, single-subject lease actions can be ordered by
/// subject. A mixed action always keeps its place and its own WAL frame.
pub(super) fn single_subject(delta: Option<&worth_relational::RootDelta>) -> Option<EntityId> {
    let worth_relational::RootDelta::Transaction {
        ops,
        writes,
        effects,
    } = delta?
    else {
        return None;
    };
    if !ops.is_empty() || !effects.is_empty() {
        return None;
    }
    let mut subject = None;
    for write in writes {
        let cluster = write.key.cluster();
        if cluster == SystemCluster::Leases.id() && subject.is_none() {
            subject = Some(write.key.entity());
        } else if cluster != SystemCluster::LeaseExpiries.id() {
            return None;
        }
    }
    subject
}

impl Home {
    // A transaction cannot borrow the clock of a different open Home,
    // even another instance configured with the same logical Home id.
    fn lease_now(&self, pin: &SnapshotPin) -> Result<Timestamp, Error> {
        if !pin.belongs_to(&self.shared.pins) {
            return Err(Error::ForeignView);
        }
        self.now()
    }

    /// Reserve an active subject for an active holder in this action.
    /// Only an absent row compares equal to `None`.
    pub fn acquire_lease(
        &self,
        tx: &mut Tx,
        subject: EntityId,
        holder: EntityId,
        prior: Option<u64>,
        ttl: Duration,
    ) -> Result<LeaseGrant, Error> {
        tx.acquire_for(|pin| self.lease_now(pin), subject, holder, prior, ttl)
    }

    /// Extend a live generation, preserving its holder.
    pub fn renew_lease(
        &self,
        tx: &mut Tx,
        subject: EntityId,
        generation: u64,
        ttl: Duration,
    ) -> Result<LeaseGrant, Error> {
        tx.renew_for(|pin| self.lease_now(pin), subject, generation, ttl)
    }

    /// The first unreleased deadline strictly after the Home clock.
    pub fn next_lease_expiry(&self) -> Result<Option<Timestamp>, Error> {
        self.root()?.home_rows.lease_expiry(self.now()?)
    }
}
