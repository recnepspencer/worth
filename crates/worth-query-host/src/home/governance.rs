//! The home-wide governance plane. Principals, group memberships, grants
//! (time-bounded, attenuating, delegable) and branch protection are home
//! rows keyed by principal or branch: an undo, a checkout or a fork never
//! rewinds or resurrects them.

use worth_authz::{BranchProtection, Grant, GrantTarget};
use worth_id::{BranchId, EntityId, TableId};
use worth_relational::{Sharing, Tx, MAIN};

use super::Core;
use crate::schema::name_id;
use crate::Error;

/// A principal: the identity sessions act and read as.
pub type PrincipalId = EntityId;

/// Governance of one home.
pub struct Governance<'h> {
    core: &'h Core,
}

impl<'h> Governance<'h> {
    pub(super) fn new(core: &'h Core) -> Self {
        Self { core }
    }

    /// One home-row change, published without moving any branch.
    fn change(
        &self,
        change: impl FnOnce(&mut Tx) -> Result<(), worth_relational::Error>,
    ) -> Result<(), Error> {
        self.core.admit()?;
        let mut tx = self.core.rel.begin(MAIN)?;
        change(&mut tx)?;
        self.core.rel.commit(tx).into_result()?;
        Ok(())
    }

    /// The principal named `key` (a login, a service account), registered
    /// active. The same key always names the same principal.
    pub fn register_principal(&self, key: &[u8]) -> Result<PrincipalId, Error> {
        let digest = blake3::Hasher::new_derive_key("worth.host.principal.v1")
            .update(key)
            .finalize();
        let slot = u64::from_le_bytes(digest.as_bytes()[..8].try_into().expect("eight bytes")) >> 1;
        let principal = EntityId::new(
            TableId::new(name_id("table", "worth.host.principal")),
            slot,
            0,
        );
        self.change(|tx| tx.set_principal(principal, true))?;
        Ok(principal)
    }

    /// The grant id `label` names in this home; the same label always
    /// names the same grant, so installing it again replaces it.
    pub fn grant_id(&self, label: &[u8]) -> EntityId {
        let digest = blake3::Hasher::new_derive_key("worth.host.grant.v1")
            .update(label)
            .finalize();
        let slot = u64::from_le_bytes(digest.as_bytes()[..8].try_into().expect("eight bytes")) >> 1;
        EntityId::new(TableId::new(name_id("table", "worth.host.grant")), slot, 0)
    }

    /// Deactivates `principal`: from the next decision on it holds no
    /// right, whatever its grants say.
    pub fn deactivate_principal(&self, principal: PrincipalId) -> Result<(), Error> {
        self.change(|tx| tx.set_principal(principal, false))
    }

    pub fn add_member(&self, member: PrincipalId, group: PrincipalId) -> Result<(), Error> {
        self.change(|tx| tx.add_member(member, group))
    }

    pub fn remove_member(&self, member: PrincipalId, group: PrincipalId) -> Result<(), Error> {
        self.change(|tx| tx.remove_member(member, group))
    }

    /// Installs `grant`; its validity window, parent grant and delegability
    /// are decided against the home clock at every read and write.
    pub fn grant(&self, grant: &Grant) -> Result<(), Error> {
        self.change(|tx| tx.grant(grant))
    }

    /// Revokes grant `grant` on `target`; reads after it no longer see what
    /// it disclosed, including the next page of an open cursor.
    pub fn revoke(&self, target: GrantTarget, grant: EntityId) -> Result<(), Error> {
        self.change(|tx| tx.revoke(target, grant))
    }

    /// Shares `branch` under `protection` (direct-write, merge, delete and
    /// branching isolation flags).
    pub fn protect(&self, branch: BranchId, protection: BranchProtection) -> Result<(), Error> {
        self.core.admit()?;
        self.core
            .rel
            .set_sharing(branch, Sharing::Shared(protection))?;
        Ok(())
    }

    /// `branch`'s protection as its home row holds it.
    pub fn protection(&self, branch: BranchId) -> Result<BranchProtection, Error> {
        Ok(self.core.rel.protection(branch)?)
    }
}
