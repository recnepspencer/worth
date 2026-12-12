//! The authority plane read from the latest published root without a
//! transaction: each principal's standing and the grants on one target,
//! decoded by the same reader every authorization decision takes. These
//! are the home's own rows for governance and registration checks.
//! No authority row is disclosed to a principal.

use std::collections::BTreeSet;

use worth_authz::{Ability, FactReader, Grant, GrantTarget, PrincipalStatus};
use worth_id::{Derivation, Domain, EntityId, Stamp};

use super::Home;
use crate::commit::MAIN;
use crate::constraints::{grant_key, principal_key, Facts, Lane, Reach};
use crate::rows::RowKey;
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

fn witness(hash: Derivation, key: &RowKey, stamp: Stamp) -> Derivation {
    hash.fixed(&key.cluster().to_le_bytes())
        .fixed(&key.entity().to_le_bytes())
        .fixed(&key.item().to_le_bytes())
        .fixed(&stamp.epoch().get().to_le_bytes())
        .fixed(&stamp.seq().get().to_le_bytes())
}

impl ReadView {
    /// Identity of the entry grants behind a reporter's already authorized
    /// view. Reissuing even the same grant id changes its home row stamp.
    /// Memberships and delegated parents participate, but row grants and
    /// the branch relation epoch cannot decide Enter.
    pub fn report_entry_witness(&self) -> Result<[u8; 32], Error> {
        let rows = &self.root.home_rows;
        let lanes = self.root.authority.of(rows)?;
        let principal = self.audience.principal();
        let groups = self.root.membership.of(rows)?.reachable_from(principal);
        let mut hash = Derivation::new(Domain::Posture).fixed(b"report-entry");
        let mut pending = BTreeSet::new();
        for subject in std::iter::once(principal).chain(groups) {
            for (key, row) in lanes.lane(Lane::Subject(subject)) {
                if matches!(row.reach, Reach::Group(_)) {
                    hash = witness(hash, key, row.stamp);
                }
            }
            pending.extend(
                lanes
                    .lane(Lane::SubjectOn(subject, self.branch))
                    .map(|(key, _)| key.item()),
            );
        }
        let facts = Facts::new(rows, &self.head.snapshot.rows);
        let target = GrantTarget::Branch(self.branch);
        let mut seen = BTreeSet::new();
        while let Some(id) = pending.pop_first() {
            if !seen.insert(id) {
                continue;
            }
            let Some(grant) = facts.grant(target, id) else {
                continue;
            };
            if !grant.rights().contains(Ability::Enter) || !grant.is_live_at(self.audience.at()) {
                continue;
            }
            let key = grant_key(target, id);
            let row = rows
                .get(&key)?
                .ok_or(Error::Corrupt("missing reporter grant"))?;
            hash = witness(hash, &key, row.stamp());
            pending.extend(grant.parent_grant());
        }
        facts.settle()?;
        Ok(hash.finish())
    }
}
