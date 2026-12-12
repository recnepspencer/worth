//! The authority plane read from the latest published root without a
//! transaction: each principal's standing and the grants on one target,
//! decoded by the same reader every authorization decision takes. These
//! are the home's own rows for governance and registration checks.
//! No authority row is disclosed to a principal.

use worth_authz::{FactReader, Grant, GrantTarget, PrincipalStatus};
use worth_id::{EntityId, Stamp};

use super::Home;
use crate::commit::MAIN;
use crate::constraints::{principal_key, Facts};
use crate::{ConflictReason, Error, ReadView};

impl Home {
    /// `principal`'s standing as the home's rows hold it: `Unknown` for
    /// one never registered.
    pub fn principal_status(&self, principal: EntityId) -> Result<PrincipalStatus, Error> {
        self.authority(|facts| facts.principal_status(principal))
    }

    /// Registration that admitted this reporter. A later reactivation
    /// starts a new lifetime even for the same stable principal id.
    pub fn report_registration(&self, view: &ReadView) -> Result<Stamp, Error> {
        let principal = view.audience().principal();
        let registration = view
            .root
            .home_rows
            .get(&principal_key(principal))?
            .ok_or(Error::Corrupt("missing reporter registration"))?
            .stamp();
        if !self.registration_current(principal, registration)? {
            return Err(Error::Conflict(ConflictReason::ObservationUnavailable));
        }
        Ok(registration)
    }

    /// Whether this registration still owns its volatile reports.
    pub fn registration_current(
        &self,
        principal: EntityId,
        registration: Stamp,
    ) -> Result<bool, Error> {
        Ok(self
            .root()?
            .home_rows
            .get(&principal_key(principal))?
            .is_some_and(|row| row.stamp() == registration))
    }

    /// Every grant installed on `target`, live or not, in grant-id order.
    pub fn grants_on(&self, target: GrantTarget) -> Result<Vec<Grant>, Error> {
        self.authority(|facts| {
            let mut grants = Vec::new();
            facts.grants_on(target, &mut grants);
            grants
        })
    }

    /// `read` over the authority rows of the latest root. They are home
    /// rows, so the main branch's rows only complete the reader.
    fn authority<T>(&self, read: impl FnOnce(&dyn FactReader) -> T) -> Result<T, Error> {
        let root = self.root()?;
        let head = root.head(MAIN)?;
        let facts = Facts::new(&root.home_rows, &head.snapshot.rows);
        let answer = read(&facts);
        facts.settle()?;
        Ok(answer)
    }
}
