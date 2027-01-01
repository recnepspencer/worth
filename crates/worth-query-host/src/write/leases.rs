//! Lease mutations and deadlines belong to the declared action's
//! transaction. The global wake belongs to the Home owner alone.

use std::time::Duration;

use worth_id::EntityId;
use worth_query_decl::lowering::WorthAction;
use worth_query_decl::{lowering::ProgramScope, WorthProgram};

use super::Draft;
use crate::{Error, LeaseGrant};
use worth_query_decl::Timestamp;

impl<P: WorthProgram, A: WorthAction> Draft<'_, P, A> {
    /// On MAIN, acquire a first grant with `None`, or compare against the exact
    /// generation of a released or expired grant. TTLs are positive whole
    /// microseconds. The grant is provisional until the action commits.
    /// A holder placed on MAIN must be visible to the caller there.
    #[inline]
    pub fn acquire_lease(
        &mut self,
        subject: EntityId,
        holder: EntityId,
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
        subject: EntityId,
        generation: u64,
        ttl: Duration,
    ) -> Result<LeaseGrant, Error> {
        Ok(self
            .inner
            .core
            .rel
            .renew_lease(self.inner.tx, subject, generation, ttl)?)
    }

    /// On MAIN, release a live grant of the exact generation.
    #[inline]
    pub fn release_lease(&mut self, subject: EntityId, generation: u64) -> Result<(), Error> {
        Ok(self.inner.tx.release_lease(subject, generation)?)
    }
}

impl<P: ProgramScope, A: WorthAction> Draft<'_, P, A> {
    /// The home's clock, read afresh. Rely on a reading only through
    /// [`Self::require`] (`Precondition::Before`): a commit may seal later.
    #[inline]
    pub fn now(&self) -> Result<Timestamp, Error> {
        self.inner.now()
    }
}

impl crate::write::DraftCore<'_> {
    pub(super) fn now(&self) -> Result<Timestamp, Error> {
        self.core.now()
    }

    pub(super) fn require_before(&mut self, deadline: Timestamp) -> Result<(), Error> {
        if deadline.is_expired_at(self.now()?) {
            return Err(Error::lease_changed());
        }
        self.tx.require_before(deadline);
        Ok(())
    }
}
