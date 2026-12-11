//! The authority plane read from the latest published root without a
//! transaction: each principal's standing and the grants on one target,
//! decoded by the same reader every authorization decision takes. These
//! are the home's own rows, for its owner's governance; no branch view or
//! principal is involved, so nothing here discloses to a principal.

use worth_authz::{FactReader, Grant, GrantTarget, PrincipalStatus};
use worth_id::EntityId;

use super::Home;
use crate::commit::MAIN;
use crate::constraints::Facts;
use crate::Error;

impl Home {
    /// `principal`'s standing as the home's rows hold it: `Unknown` for
    /// one never registered.
    pub fn principal_status(&self, principal: EntityId) -> Result<PrincipalStatus, Error> {
        self.authority(|facts| facts.principal_status(principal))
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
