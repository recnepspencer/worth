//! Lease mutations and deadlines belong to the declared action's
//! transaction. The global wake belongs to the Home owner alone.

use std::time::Duration;

use worth_query_decl::{Declares, Entity, EntityRef, WorthAction, WorthEntity, WorthProgram};

use super::Draft;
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

    /// Rely on this row's declared deadline, now and at publication.
    /// An absent optional deadline imposes no time limit.
    pub fn rely_on_valid<E: WorthEntity>(&mut self, row: EntityRef<E>) -> Result<(), Error>
    where
        P: Declares<Entity, E>,
    {
        let declared = self
            .core
            .program
            .entity(E::ROW_NAME)
            .filter(|e| **e == E::ENTITY)
            .ok_or(Error::Undeclared { name: E::ROW_NAME })?;
        let (field, _) = declared.deadline().ok_or(Error::unsupported(
            E::ROW_NAME,
            "reliance requires valid_until",
        ))?;
        let slots = self
            .fields()?
            .read_slots((E::ENTITY.table(), row.id()), &[usize::from(field)])?
            .ok_or(Error::NotFound(row.id()))?;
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
        self.core.require_open()?;
        Ok(self.core.rel.next_lease_expiry()?)
    }
}
