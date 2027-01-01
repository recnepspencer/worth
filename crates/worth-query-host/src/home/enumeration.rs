//! What an owner's attempt enumerates of the home's grants.

use worth_authz::{Grant, GrantTarget};

use super::GovernanceTx;
use crate::Error;

impl<P, const WRITE: bool> GovernanceTx<'_, P, WRITE> {
    /// Every installed grant on this target in grant-id order, including
    /// grants outside their validity windows.
    pub fn list_grants(&mut self, target: GrantTarget) -> Result<Vec<Grant>, Error> {
        Ok(self.tx.list_grants(target)?)
    }
}

impl<P: worth_query_decl::WorthProgram, const WRITE: bool> GovernanceTx<'_, P, WRITE> {
    /// True if all grants installed by this role still match the enrollment.
    /// This checks membership, not the effective permissions of a session.
    pub fn has_role<R: super::Role<P>>(
        &mut self,
        who: worth_id::EntityId,
        role: &R,
    ) -> Result<bool, Error> {
        let mut enrolled = None;
        role.grants(|label, target, rights, delegable| {
            let grant = Grant::allow(
                super::Home::<P>::role_grant::<R>(who, label),
                who,
                rights,
                target,
            );
            let expected = if delegable { grant.delegable() } else { grant };
            let found = self.list_grants(target)?.contains(&expected);
            enrolled = Some(enrolled.unwrap_or(true) && found);
            Ok(())
        })?;
        Ok(enrolled.unwrap_or(false))
    }
}
