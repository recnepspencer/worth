//! The home-wide governance plane. Principals, group memberships, grants
//! (time-bounded, attenuating, delegable) and branch protection are home
//! rows keyed by principal or branch: an undo, a checkout or a fork never
//! rewinds or resurrects them. Each change is one home transaction of the
//! spine; the spine's postures are read from these rows, so the postures
//! a change reaches move with it and no others do. The plane belongs to the
//! home's owner: a session never reaches it, so no principal reads who
//! else holds what through it. A session changes grants and memberships
//! only on its own authority, through
//! [`Session`](crate::Session).
//!
//! A program declaring a principal entity mints every principal in that
//! entity's table, so an action may place the principal on a branch
//! ([`Draft::place_principal`](crate::Draft::place_principal)) under the id registered here.
//! The standing (registered, active, suspended) stays here, never
//! rewound; the branch holds only the placement and its edges.

use worth_authz::{BranchProtection, GrantTarget, PrincipalStatus, PurposeId};
use worth_home::{AuditEffect, BreakGlassAudit, BreakGlassRequest, Elevation, PostureChange};
use worth_id::{BranchId, EntityId};
use worth_relational::{Sharing, Tx};

use super::{Core, GovernanceTx};
use crate::Error;

/// Governance of one home.
pub struct Governance<'h> {
    core: &'h std::sync::Arc<Core>,
}

impl<'h> Governance<'h> {
    pub(super) fn new(core: &'h std::sync::Arc<Core>) -> Self {
        Self { core }
    }

    /// One home-row change, published in its own transaction without
    /// moving any branch, run again when a racing commit moved a row it read.
    pub(super) fn change(
        &self,
        write: impl Fn(&mut Tx) -> Result<(), worth_relational::Error>,
    ) -> Result<(), Error> {
        super::govern::transact(self.core, |g: &mut GovernanceTx<'_, ()>| Ok(write(g.tx)?))
            .map(drop)
    }

    /// The principal `key` names and its standing: `Unknown` when it was
    /// never registered, `Suspended` once deactivated. It changes nothing, so a deactivated
    /// principal stays deactivated.
    pub fn find_principal(&self, key: &[u8]) -> Result<(EntityId, PrincipalStatus), Error> {
        let principal = self.core.lowered.schema().principal_named(key);
        Ok((principal, self.principal_status(principal)?))
    }

    /// `principal`'s standing as the home's rows hold it: `Unknown` for one
    /// never registered.
    pub fn principal_status(&self, principal: EntityId) -> Result<PrincipalStatus, Error> {
        self.core.require_open()?;
        Ok(self.core.rel.principal_status(principal)?)
    }

    /// Whether grant `grant` on `target` stands at the home's clock for
    /// `purpose`: live, open to that purpose, held by an active subject,
    /// and granting some right behind a parent chain whose every ancestor
    /// is live, delegable and lent by an active grantor. An absent or
    /// revoked grant does not stand.
    pub fn grant_stands(
        &self,
        target: GrantTarget,
        grant: EntityId,
        purpose: Option<PurposeId>,
    ) -> Result<bool, Error> {
        self.core.require_open()?;
        Ok(self.core.rel.grant_stands(target, grant, purpose)?)
    }

    /// Deactivates `principal`: from the next decision on it holds no
    /// right, whatever its grants say.
    pub fn deactivate_principal(&self, principal: EntityId) -> Result<(), Error> {
        self.change(|tx| tx.set_principal(principal, false))
    }

    /// Shares `branch` under `protection` (direct-write, merge, delete and
    /// branching isolation flags).
    pub fn protect(&self, branch: BranchId, protection: BranchProtection) -> Result<(), Error> {
        self.core.require_open()?;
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
    pub fn watch_postures(&self) -> Result<worth_signal::DeliveryCursor<PostureChange>, Error> {
        self.core.require_open()?;
        Ok(self.core.rel.watch_posture())
    }

    /// Emergency elevation is available only on `MAIN`. The principal
    /// must hold break-glass there, give a reason and request a
    /// positive time of at most a day. The emergency grant and its audit
    /// record land in one commit on the branch; no undo or revert passes
    /// that commit, and the grant lapses on the home clock with no commit,
    /// never to return however the clock is set back. Every posture the
    /// grant reaches moves, so [`Self::watch_postures`] is told at once.
    pub fn activate_break_glass(&self, request: &BreakGlassRequest) -> Result<Elevation, Error> {
        self.core.require_open()?;
        Ok(self.core.rel.activate_break_glass(request)?)
    }

    /// Every emergency elevation this home recorded, oldest first.
    pub fn break_glass_audits(&self) -> Result<Vec<BreakGlassAudit>, Error> {
        self.core.require_open()?;
        let effects = self.core.rel.effects()?;
        Ok(effects
            .iter()
            .filter_map(|record| match AuditEffect::of(record.intent()) {
                Ok(AuditEffect::Elevated(audit)) => Some(Ok(audit)),
                Ok(AuditEffect::ProbeResumed(_) | AuditEffect::Outbound(_)) => None,
                Err(corrupt) => Some(Err(corrupt)),
            })
            .collect::<Result<_, _>>()?)
    }

    /// `branch`'s protection as the program's policies enforce what its
    /// home row holds.
    pub fn protection(&self, branch: BranchId) -> Result<BranchProtection, Error> {
        Ok(self.core.rel.protection(branch)?)
    }
}
