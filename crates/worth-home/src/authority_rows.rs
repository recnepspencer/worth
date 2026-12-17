//! The authority plane read from the latest published root without a
//! transaction: each principal's standing, its groups, and the grants on
//! one target or held by one principal, read from the same rows every
//! authorization decision takes. These are the home's own rows for
//! governance and registration checks.
//! No authority row is disclosed to a principal.

use std::collections::BTreeSet;

use worth_authz::{Authorizer, FactReader, Grant, GrantTarget, PrincipalStatus, PurposeId};
use worth_id::{EntityId, Stamp};

use super::Home;
use worth_relational::MAIN;
use worth_relational::{principal_key, Facts};
use worth_relational::{ConflictReason, Error, ReadView};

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
        let registration = view.reporter_stamp()?;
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

    pub fn linked_principals(&self, principal: EntityId) -> Result<Vec<EntityId>, Error> {
        let links = self.authority(|facts| {
            Authorizer::new(facts, self.shared.schema.policy()).linked_principals(principal)
        })??;
        Ok(links.into_iter().collect())
    }

    pub fn approval_groups(
        &self,
        branch: worth_id::BranchId,
    ) -> Result<Vec<(EntityId, std::num::NonZeroU8)>, Error> {
        self.authority(|facts| facts.approval_groups(branch))
    }

    /// Every grant installed on `target`, live or not, in grant-id order.
    pub fn grants_on(&self, target: GrantTarget) -> Result<Vec<Grant>, Error> {
        self.authority(|facts| {
            let mut grants = Vec::new();
            facts.grants_on(target, &mut grants);
            grants
        })
    }

    /// Every group `principal` belongs to transitively, ascending.
    pub fn principal_groups(&self, principal: EntityId) -> Result<Vec<EntityId>, Error> {
        Ok(self
            .root()?
            .principal_groups(principal)?
            .into_iter()
            .collect())
    }

    /// Every grant installed for `principal` itself on any target, live or
    /// not, in `(target, id)` order.
    pub fn grants_held_by(&self, principal: EntityId) -> Result<Vec<Grant>, Error> {
        self.root()?.grants_held_by(&BTreeSet::from([principal]))
    }

    /// Every grant installed for `principal` or one of its groups, read
    /// from one root, in `(target, id)` order.
    pub fn grants_reaching(&self, principal: EntityId) -> Result<Vec<Grant>, Error> {
        let root = self.root()?;
        let mut subjects = root.principal_groups(principal)?;
        subjects.insert(principal);
        root.grants_held_by(&subjects)
    }

    /// Whether grant `grant` on `target` stands at the home's clock for
    /// `purpose`, as [`Authorizer::grant_stands_until`] alone decides.
    pub fn grant_stands(
        &self,
        target: GrantTarget,
        grant: EntityId,
        purpose: Option<PurposeId>,
    ) -> Result<bool, Error> {
        let now = self.now()?;
        let policy = self.shared.schema.policy();
        self.authority(|facts| {
            let authorizer = Authorizer::new(facts, policy);
            (authorizer.grant_stands_until((target, grant), None, now, purpose)).is_ok()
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
