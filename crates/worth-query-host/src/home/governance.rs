//! The home-wide governance plane. Principals, group memberships, grants
//! (time-bounded, attenuating, delegable) and branch protection are home
//! rows keyed by principal or branch: an undo, a checkout or a fork never
//! rewinds or resurrects them. Each change advances, in its own
//! transaction, the authority lanes of exactly what it names, so the
//! disclosure postures it reaches move with it and no others do.

use worth_authz::{BranchProtection, Grant, GrantTarget};
use worth_id::{BranchId, Domain, EntityId, TableId};
use worth_relational::{Sharing, Tx};

use super::{AuthorityChange, Core};
use crate::lifecycle::FrontDoorOp;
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

    /// One home-row change, published without moving any branch, moving
    /// the postures of exactly the principals `change` reaches.
    fn change(
        &self,
        change: &AuthorityChange<'_>,
        write: impl FnOnce(&mut Tx) -> Result<(), worth_relational::Error>,
    ) -> Result<(), Error> {
        self.core.admit(FrontDoorOp::Governance)?;
        self.core.posture.change(self.core, change, write)
    }

    /// The principal named `key` (a login, a service account), registered
    /// active. The same key always names the same principal.
    pub fn register_principal(&self, key: &[u8]) -> Result<PrincipalId, Error> {
        let slot = Domain::Principal.slot(key);
        let principal = EntityId::new(
            TableId::new(name_id("table", "worth.host.principal")),
            slot,
            0,
        );
        let change = AuthorityChange::Principal(principal);
        self.change(&change, |tx| tx.set_principal(principal, true))?;
        Ok(principal)
    }

    /// The grant id `label` names in this home; the same label always
    /// names the same grant, so installing it again replaces it.
    pub fn grant_id(&self, label: &[u8]) -> EntityId {
        let slot = Domain::Grant.slot(label);
        EntityId::new(TableId::new(name_id("table", "worth.host.grant")), slot, 0)
    }

    /// Deactivates `principal`: from the next decision on it holds no
    /// right, whatever its grants say.
    pub fn deactivate_principal(&self, principal: PrincipalId) -> Result<(), Error> {
        let change = AuthorityChange::Principal(principal);
        self.change(&change, |tx| tx.set_principal(principal, false))
    }

    pub fn add_member(&self, member: PrincipalId, group: PrincipalId) -> Result<(), Error> {
        let joined = true;
        let change = AuthorityChange::Membership {
            member,
            group,
            joined,
        };
        self.change(&change, |tx| tx.add_member(member, group))
    }

    pub fn remove_member(&self, member: PrincipalId, group: PrincipalId) -> Result<(), Error> {
        let joined = false;
        let change = AuthorityChange::Membership {
            member,
            group,
            joined,
        };
        self.change(&change, |tx| tx.remove_member(member, group))
    }

    /// Installs `grant`; its validity window, parent grant and delegability
    /// are decided against the home clock at every read and write.
    pub fn grant(&self, grant: &Grant) -> Result<(), Error> {
        self.change(&AuthorityChange::Grant(grant), |tx| tx.grant(grant))
    }

    /// Revokes grant `grant` on `target`; reads after it no longer see what
    /// it disclosed, including the next page of an open cursor.
    pub fn revoke(&self, target: GrantTarget, grant: EntityId) -> Result<(), Error> {
        let change = AuthorityChange::Revoke(target, grant);
        self.change(&change, |tx| tx.revoke(target, grant))
    }

    /// Shares `branch` under `protection` (direct-write, merge, delete and
    /// branching isolation flags).
    pub fn protect(&self, branch: BranchId, protection: BranchProtection) -> Result<(), Error> {
        self.core.admit(FrontDoorOp::Governance)?;
        let change = AuthorityChange::Protection(branch);
        self.core.posture.around(self.core, &change, || {
            let shared = Sharing::Shared(protection);
            Ok(self.core.rel.set_sharing(branch, shared).map(|_| ())?)
        })
    }

    /// `branch`'s protection as its home row holds it.
    pub fn protection(&self, branch: BranchId) -> Result<BranchProtection, Error> {
        Ok(self.core.rel.protection(branch)?)
    }
}
