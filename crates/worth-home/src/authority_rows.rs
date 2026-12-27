//! Single standing checks on the published root. Enumerations belong to
//! the transaction so related reads share a snapshot and a commit fence.

use worth_authz::{Authorizer, FactReader, GrantTarget, PrincipalStatus, PurposeId};
use worth_id::{EntityId, Stamp};

use super::Home;
use worth_relational::MAIN;
use worth_relational::{principal_key, Facts};
use worth_relational::{ConflictReason, Error, ReadView};

impl Home {
    /// `principal`'s standing as the home's rows hold it: `Unknown` for
    /// one never registered.
    pub fn principal_status(&self, principal: EntityId) -> Result<PrincipalStatus, Error> {
        worth_relational::admit::<worth_relational::PinSnapshotOp>(&self.shared.admission)?;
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

    /// Whether grant `grant` on `target` stands at the home's clock for
    /// `purpose`, as [`Authorizer::grant_stands_until`] alone decides.
    pub fn grant_stands(
        &self,
        target: GrantTarget,
        grant: EntityId,
        purpose: Option<PurposeId>,
    ) -> Result<bool, Error> {
        worth_relational::admit::<worth_relational::PinSnapshotOp>(&self.shared.admission)?;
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
