//! Lease mutations and deadlines belong to the declared action's
//! transaction. The global wake belongs to the Home owner alone.

use std::time::Duration;

use worth_query_decl::{WorthAction, WorthProgram};

use super::Draft;
use crate::lifecycle::FrontDoorOp;
use crate::{Error, Home, LeaseGrant, PrincipalId, Timestamp};

impl<P: WorthProgram, A: WorthAction> Draft<'_, P, A> {
    /// On MAIN, acquire a first grant with `None`, or compare against the exact
    /// generation of a released or expired grant. TTLs are positive whole
    /// microseconds. The grant is provisional until the action commits.
    /// A holder placed on MAIN must be visible to the caller there.
    pub fn acquire_lease(
        &mut self,
        subject: PrincipalId,
        holder: PrincipalId,
        prior: Option<u64>,
        ttl: Duration,
    ) -> Result<LeaseGrant, Error> {
        Ok(self
            .core
            .rel
            .acquire_lease(self.tx, subject, holder, prior, ttl)?)
    }

    /// On MAIN, extend a live grant to a strictly later deadline.
    pub fn renew_lease(
        &mut self,
        subject: PrincipalId,
        generation: u64,
        ttl: Duration,
    ) -> Result<LeaseGrant, Error> {
        Ok(self
            .core
            .rel
            .renew_lease(self.tx, subject, generation, ttl)?)
    }

    /// On MAIN, release a generation without erasing its high-water mark.
    pub fn release_lease(&mut self, subject: PrincipalId, generation: u64) -> Result<(), Error> {
        Ok(self.tx.release_lease(subject, generation)?)
    }

    /// The home's clock, read afresh. Rely on a reading only through
    /// [`Self::require_before`]: a commit may seal later.
    pub fn now(&self) -> Result<Timestamp, Error> {
        self.core.now()
    }

    /// Refuses with [`Error::LeaseChanged`] once `deadline` has passed, now
    /// and again when the commit seals; the earliest deadline required wins.
    pub fn require_before(&mut self, deadline: Timestamp) -> Result<(), Error> {
        if deadline.is_expired_at(self.now()?) {
            return Err(Error::LeaseChanged);
        }
        self.tx.require_before(deadline);
        Ok(())
    }
}

impl<P> Home<P> {
    /// Earliest unreleased lease expiry strictly after [`Home::clock`].
    pub fn next_lease_expiry(&self) -> Result<Option<Timestamp>, Error> {
        self.core.admit(FrontDoorOp::Read)?;
        Ok(self.core.rel.next_lease_expiry()?)
    }
}
