//! What an owner's attempt enumerates of the home's grants, groups and
//! linked identities. Everything read joins the attempt's read set.

use worth_authz::{Grant, GrantTarget, Rights};

use super::{GovernanceTx, PrincipalId};
use crate::Error;

impl<P, const WRITE: bool> GovernanceTx<'_, P, WRITE> {
    /// Every installed grant on this target in grant-id order, including
    /// grants outside their validity windows.
    pub fn list_grants(&mut self, target: GrantTarget) -> Result<Vec<Grant>, Error> {
        Ok(self.tx.list_grants(target)?)
    }

    /// Transitive groups in ascending order, excluding the principal even on a cycle.
    pub fn principal_groups(&mut self, principal: PrincipalId) -> Result<Vec<PrincipalId>, Error> {
        Ok(self.tx.principal_groups(principal)?)
    }

    /// Direct grants on all targets, including inherited branch grants,
    /// in (target, id) order, whether or not they stand.
    pub fn grants_held_by(&mut self, principal: PrincipalId) -> Result<Vec<Grant>, Error> {
        Ok(self.tx.grants_held_by(principal)?)
    }

    /// Installed grants held by this principal or any transitive group,
    /// in (target, id) order, whether or not they stand.
    pub fn grants_reaching(&mut self, principal: PrincipalId) -> Result<Vec<Grant>, Error> {
        Ok(self.tx.grants_reaching(principal)?)
    }

    /// What each allow reaching this principal, its own or a group's, may
    /// ever open on its target ([`worth_authz::may_ever_hold`]), in target
    /// order. A deny takes nothing off the answer, for it may be lifted.
    pub fn may_ever_hold(
        &mut self,
        principal: PrincipalId,
    ) -> Result<Vec<(GrantTarget, Rights)>, Error> {
        Ok(worth_authz::may_ever_hold(
            &self.tx.grants_reaching(principal)?,
        ))
    }

    /// All other identities linked to this author, transitively, in id order.
    pub fn linked_principals(&mut self, principal: PrincipalId) -> Result<Vec<PrincipalId>, Error> {
        Ok(self.tx.linked_principals(principal)?)
    }
}
