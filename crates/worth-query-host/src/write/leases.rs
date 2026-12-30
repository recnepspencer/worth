//! Lease mutations and deadlines belong to the declared action's
//! transaction. The global wake belongs to the Home owner alone.

use std::time::Duration;

use worth_query_decl::{WorthAction, WorthProgram};

use super::Draft;
use crate::{Error, Home, LeaseGrant, PrincipalId, Timestamp};

impl<P: WorthProgram, A: WorthAction> Draft<'_, P, A> {
    /// On MAIN, acquire a first grant with `None`, or compare against the exact
    /// generation of a released or expired grant. TTLs are positive whole
    /// microseconds. The grant is provisional until the action commits.
    /// A holder placed on MAIN must be visible to the caller there.
    #[inline]
    pub fn acquire_lease(
        &mut self,
        subject: PrincipalId,
        holder: PrincipalId,
        prior: Option<u64>,
        ttl: Duration,
    ) -> Result<LeaseGrant, Error> {
        Ok(self
            .inner
            .core
            .rel
            .acquire_lease(self.inner.tx, subject, holder, prior, ttl)?)
    }

    /// On MAIN, extend a live grant to a strictly later deadline.
    #[inline]
    pub fn renew_lease(
        &mut self,
        subject: PrincipalId,
        generation: u64,
        ttl: Duration,
    ) -> Result<LeaseGrant, Error> {
        Ok(self
            .inner
            .core
            .rel
            .renew_lease(self.inner.tx, subject, generation, ttl)?)
    }

    /// On MAIN, release a generation without erasing its high-water mark.
    #[inline]
    pub fn release_lease(&mut self, subject: PrincipalId, generation: u64) -> Result<(), Error> {
        Ok(self.inner.tx.release_lease(subject, generation)?)
    }
}

impl<P: worth_query_decl::ProgramScope, A: WorthAction> Draft<'_, P, A> {
    /// The home's clock, read afresh. Rely on a reading only through
    /// [`Self::require_before`]: a commit may seal later.
    #[inline]
    pub fn now(&self) -> Result<Timestamp, Error> {
        self.inner.now()
    }

    /// Refuses with [`Error::LeaseChanged`] once `deadline` has passed, now
    /// and again when the commit seals; the earliest deadline required wins.
    #[inline]
    pub fn require_before(&mut self, deadline: Timestamp) -> Result<(), Error> {
        self.inner.require_before(deadline)
    }
}

impl crate::write::DraftCore<'_> {
    pub(super) fn now(&self) -> Result<Timestamp, Error> {
        self.core.now()
    }

    pub(super) fn require_before(&mut self, deadline: Timestamp) -> Result<(), Error> {
        if deadline.is_expired_at(self.now()?) {
            return Err(Error::LeaseChanged);
        }
        self.tx.require_before(deadline);
        Ok(())
    }
}

impl<P> Home<P> {
    /// Earliest unreleased lease expiry strictly after [`Home::clock`].
    #[inline]
    pub fn next_lease_expiry(&self) -> Result<Option<Timestamp>, Error> {
        self.core.require_open()?;
        Ok(self.core.rel.next_lease_expiry()?)
    }
}
