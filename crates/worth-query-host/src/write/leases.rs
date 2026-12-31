//! Lease mutations and deadlines belong to the declared action's
//! transaction. The global wake belongs to the Home owner alone.

use std::time::Duration;

use worth_id::EntityId;
use worth_query_decl::lowering::{Declares, Entity, EntityDecl, WorthAction, WorthEntity};
use worth_query_decl::{lowering::ProgramScope, EntityRef, WorthProgram};

use super::Draft;
use crate::{Error, Home, LeaseGrant};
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

    /// On MAIN, release a generation without erasing its high-water mark.
    #[inline]
    pub fn release_lease(&mut self, subject: EntityId, generation: u64) -> Result<(), Error> {
        Ok(self.inner.tx.release_lease(subject, generation)?)
    }
}

impl<P: ProgramScope, A: WorthAction> Draft<'_, P, A> {
    /// Rely on this row's declared deadline, now and at publication.
    /// An absent optional deadline imposes no time limit.
    #[inline]
    pub fn rely_on_valid<E: WorthEntity>(&mut self, row: EntityRef<E>) -> Result<(), Error>
    where
        P: Declares<Entity, E>,
    {
        self.inner.rely_on_valid(row.id(), E::ROW_NAME, &E::ENTITY)
    }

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
    fn rely_on_valid(
        &mut self,
        row: EntityId,
        name: &'static str,
        expected: &EntityDecl,
    ) -> Result<(), Error> {
        let declared = self
            .core
            .program
            .entity(name)
            .filter(|e| *e == expected)
            .ok_or(Error::Undeclared { name })?;
        let (field, _) = declared
            .deadline()
            .ok_or(Error::unsupported(name, "reliance requires valid_until"))?;
        let slots = self
            .fields()?
            .read_slots((declared.table(), row), &[usize::from(field)])?
            .ok_or(Error::NotFound(row))?;
        match slots.as_slice() {
            [Some(worth_value::Value::Timestamp(end))] => self.require_before(*end),
            [None]
                if declared
                    .field_decls()
                    .get(usize::from(field))
                    .is_some_and(|f| f.shape().is_optional()) =>
            {
                Ok(())
            }
            _ => Err(Error::LeaseChanged),
        }
    }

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
