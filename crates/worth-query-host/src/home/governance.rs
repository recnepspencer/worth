//! The home-wide governance plane. Principals, group memberships, grants
//! (time-bounded, attenuating, delegable) and branch protection are home
//! rows keyed by principal or branch: an undo, a checkout or a fork never
//! rewinds or resurrects them. Each change is one home transaction of the
//! spine; the spine's postures are read from these rows, so the postures
//! a change reaches move with it and no others do. The plane belongs to the
//! home's owner: a session never reaches it, so no principal reads who
//! else holds what through it. A session changes grants and memberships
//! only on its own authority, through
//! [`DelegatedGovernance`](crate::DelegatedGovernance).
//!
//! A program declaring a principal entity mints every principal in that
//! entity's table, so an action may place the principal on a branch
//! ([`Draft::place_principal`](crate::Draft::place_principal)) under the id registered here.
//! The standing (registered, active, suspended) stays here, never
//! rewound; the branch holds only the placement and its edges.

use worth_authz::{BranchProtection, Grant, GrantTarget, PrincipalStatus};
use worth_id::{BranchId, Domain, EntityId, SystemTable};
use worth_query_decl::{EntityDecl, ProgramDecl};
use worth_relational::{BreakGlassAudit, BreakGlassRequest, Elevation, PostureWatch, Sharing, Tx};

use super::Core;
use crate::lifecycle::FrontDoorOp;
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

    /// One home-row change, published in its own transaction without
    /// moving any branch.
    fn change(
        &self,
        write: impl FnOnce(&mut Tx) -> Result<(), worth_relational::Error>,
    ) -> Result<(), Error> {
        let mut tx = self.core.open_home_tx(FrontDoorOp::Governance)?;
        write(&mut tx)?;
        self.core.rel.commit(tx, None).into_result()?;
        Ok(())
    }

    /// The principal named `key` (a login, a service account), registered
    /// active. The same key always names the same principal.
    pub fn register_principal(&self, key: &[u8]) -> Result<PrincipalId, Error> {
        let principal = principal_named(&self.core.program, key);
        self.change(|tx| tx.set_principal(principal, true))?;
        Ok(principal)
    }

    /// The principal `key` names and its standing: `Unknown` when it was
    /// never registered, `Suspended` once deactivated. Unlike
    /// [`Self::register_principal`] it changes nothing, so a deactivated
    /// principal stays deactivated.
    pub fn find_principal(&self, key: &[u8]) -> Result<(PrincipalId, PrincipalStatus), Error> {
        self.core.admit(FrontDoorOp::Governance)?;
        let principal = principal_named(&self.core.program, key);
        Ok((principal, self.core.rel.principal_status(principal)?))
    }

    /// Every grant installed on `target`, in grant-id order, whether its
    /// window is open, not yet open or lapsed: what [`Self::grant`]
    /// installed and [`Self::revoke`] has not removed.
    pub fn list_grants(&self, target: GrantTarget) -> Result<Vec<Grant>, Error> {
        self.core.admit(FrontDoorOp::Governance)?;
        Ok(self.core.rel.grants_on(target)?)
    }

    /// The grant id `label` names in this home; the same label always
    /// names the same grant, so installing it again replaces it.
    pub fn grant_id(&self, label: &[u8]) -> EntityId {
        grant_named(label)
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
        self.core.admit(FrontDoorOp::Governance)?;
        let shared = Sharing::Shared(protection);
        self.core.rel.set_sharing(branch, shared, None)?;
        Ok(())
    }

    /// A watch told of each change that may have moved some principal's
    /// disclosure posture: an authority row, a branch's protection, or,
    /// under a policy that discloses through relations, a branch's edges;
    /// a front door pushes a revocation from it instead of waiting for its
    /// next read. A grant window opening or lapsing moves postures with no
    /// change at all, which `PinnedSnapshot::disclosure_fingerprint` shows.
    pub fn watch_postures(&self) -> Result<PostureWatch, Error> {
        self.core.admit(FrontDoorOp::Governance)?;
        Ok(self.core.rel.watch_posture())
    }

    /// Elevates `request.principal` in an emergency: refused unless it
    /// holds break-glass on the branch, gives a reason and asks for a
    /// positive time of at most a day. The emergency grant and its audit
    /// record land in one commit on the branch; no undo or revert passes
    /// that commit, and the grant lapses on the home clock with no commit,
    /// never to return however the clock is set back. Every posture the
    /// grant reaches moves, so [`Self::watch_postures`] is told at once.
    pub fn activate_break_glass(&self, request: &BreakGlassRequest) -> Result<Elevation, Error> {
        self.core.admit(FrontDoorOp::Governance)?;
        Ok(self.core.rel.activate_break_glass(request)?)
    }

    /// Every emergency elevation this home recorded, oldest first.
    pub fn break_glass_audits(&self) -> Result<Vec<BreakGlassAudit>, Error> {
        self.core.admit(FrontDoorOp::Governance)?;
        let effects = self.core.rel.effects()?;
        Ok(effects.iter().filter_map(BreakGlassAudit::of).collect())
    }

    /// `branch`'s protection as its home row holds it.
    pub fn protection(&self, branch: BranchId) -> Result<BranchProtection, Error> {
        Ok(self.core.rel.protection(branch)?)
    }
}

/// The principal `key` names in every home of `program`: a row id of its
/// principal entity when it declares one.
fn principal_named(program: &ProgramDecl, key: &[u8]) -> PrincipalId {
    let table =
        (program.principal()).map_or(SystemTable::HostPrincipals.table(), EntityDecl::table);
    EntityId::new(table, Domain::Principal.slot(key), 0)
}

/// The grant id `label` names in every home.
pub(crate) fn grant_named(label: &[u8]) -> EntityId {
    EntityId::new(
        SystemTable::HostGrants.table(),
        Domain::Grant.slot(label),
        0,
    )
}
