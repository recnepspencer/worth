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

use worth_authz::{BranchProtection, Grant, GrantTarget, PrincipalStatus, PurposeId};
use worth_home::{AuditEffect, BreakGlassAudit, BreakGlassRequest, Elevation, PostureChange};
use worth_id::{BranchId, EntityId};
use worth_relational::{Sharing, Tx};

use super::{Core, GovernanceTx};
use crate::lifecycle::FrontDoorOp;
use crate::Error;

/// A principal: the identity sessions act and read as.
pub type PrincipalId = EntityId;

/// A provider's weak binding to an application directory. It may only
/// veto local standing or withdraw its own veto, never grant local access.
#[derive(Clone)]
pub struct StandingBinding(std::sync::Weak<Core>);

impl<P> super::Home<P> {
    /// Bind a co-hosted identity provider without keeping this home open.
    pub fn standing_binding(&self) -> StandingBinding {
        StandingBinding(std::sync::Arc::downgrade(&self.core))
    }

    /// The directories this home, as their identity provider, publishes
    /// standing to: one list for this open of the home, shared by every
    /// handle on it. A standing change holds its lock from its commit to
    /// its publication, and a new binding from its catch-up to joining the
    /// list, so neither misses the other whichever handle made it.
    pub fn standing_bindings(&self) -> &std::sync::Mutex<Vec<StandingBinding>> {
        &self.core.standing_bindings
    }

    /// Whether `other` is a handle on this same open of the home, whatever
    /// program either declares it with.
    pub fn is_same_open<O>(&self, other: &super::Home<O>) -> bool {
        std::sync::Arc::ptr_eq(&self.core, &other.core)
    }
}

impl StandingBinding {
    /// The active local principal answering this directory key.
    pub fn active_principal(&self, key: &[u8]) -> Option<PrincipalId> {
        let core = self.0.upgrade()?;
        let (id, status) = Governance::new(&core).find_principal(key).ok()?;
        (status == PrincipalStatus::Active).then_some(id)
    }

    /// Publish the provider's standing. False means the home was dropped.
    pub fn set_active(&self, key: &[u8], active: bool) -> Result<bool, Error> {
        self.set_standings([(key, active)])
    }

    /// Publish the provider's standing of every directory key in one
    /// transaction: all of them land or none. Each is idempotent; an
    /// active one for a key this home never registered records nothing,
    /// an inactive one vetoes the key before it registers. False means
    /// the home was dropped.
    pub fn set_standings<'k>(
        &self,
        standings: impl IntoIterator<Item = (&'k [u8], bool)>,
    ) -> Result<bool, Error> {
        let Some(core) = self.0.upgrade() else {
            return Ok(false);
        };
        let schema = &core.lowered.schema;
        let standings: Vec<_> = (standings.into_iter())
            .map(|(key, active)| (schema.principal_named(key), active))
            .collect();
        Governance::new(&core).change(|tx| {
            (standings.iter()).try_for_each(|&(who, active)| tx.set_provider_standing(who, active))
        })?;
        Ok(true)
    }
}

/// Governance of one home.
pub struct Governance<'h> {
    core: &'h Core,
}

impl<'h> Governance<'h> {
    pub(super) fn new(core: &'h Core) -> Self {
        Self { core }
    }

    /// One home-row change, published in its own transaction without
    /// moving any branch, run again when a racing commit moved a row it read.
    fn change(
        &self,
        write: impl Fn(&mut Tx) -> Result<(), worth_relational::Error>,
    ) -> Result<(), Error> {
        super::govern::transact(self.core, |g: &mut GovernanceTx<'_, ()>| Ok(write(g.tx)?))
    }

    /// The principal named `key` (a login, a service account), registered
    /// active. The same key always names the same principal.
    pub fn register_principal(&self, key: &[u8]) -> Result<PrincipalId, Error> {
        let principal = self.core.lowered.schema.principal_named(key);
        self.change(|tx| tx.set_principal(principal, true))?;
        Ok(principal)
    }

    /// The principal `key` names and its standing: `Unknown` when it was
    /// never registered, `Suspended` once deactivated. Unlike
    /// [`Self::register_principal`] it changes nothing, so a deactivated
    /// principal stays deactivated.
    pub fn find_principal(&self, key: &[u8]) -> Result<(PrincipalId, PrincipalStatus), Error> {
        self.core.admit(FrontDoorOp::Governance)?;
        let principal = self.core.lowered.schema.principal_named(key);
        Ok((principal, self.core.rel.principal_status(principal)?))
    }

    /// `principal`'s standing as the home's rows hold it: `Unknown` for one
    /// never registered.
    pub fn principal_status(&self, principal: PrincipalId) -> Result<PrincipalStatus, Error> {
        self.core.admit(FrontDoorOp::Governance)?;
        Ok(self.core.rel.principal_status(principal)?)
    }

    /// Every grant installed on `target`, in grant-id order, whether its
    /// window is open, not yet open or lapsed: what [`Self::grant`]
    /// installed and [`Self::revoke`] has not removed.
    pub fn list_grants(&self, target: GrantTarget) -> Result<Vec<Grant>, Error> {
        self.core.admit(FrontDoorOp::Governance)?;
        Ok(self.core.rel.grants_on(target)?)
    }

    /// Every group `principal` belongs to through one or more memberships,
    /// ascending; never `principal` itself, even on a membership cycle.
    pub fn principal_groups(&self, principal: PrincipalId) -> Result<Vec<PrincipalId>, Error> {
        self.core.admit(FrontDoorOp::Governance)?;
        Ok(self.core.rel.principal_groups(principal)?)
    }

    /// Every grant `principal` itself holds on any target (entities,
    /// scopes and each branch, a fork's inherited grants included), in
    /// `(target, id)` order, whether its window is open or not: what
    /// [`Self::list_grants`] lists for that subject.
    pub fn grants_held_by(&self, principal: PrincipalId) -> Result<Vec<Grant>, Error> {
        self.core.admit(FrontDoorOp::Governance)?;
        Ok(self.core.rel.grants_held_by(principal)?)
    }

    /// Every grant held by `principal` or by one of its
    /// [`Self::principal_groups`], read from one published root, in
    /// `(target, id)` order: everything that may reach it, before any
    /// standing, window or deny is decided.
    pub fn grants_reaching(&self, principal: PrincipalId) -> Result<Vec<Grant>, Error> {
        self.core.admit(FrontDoorOp::Governance)?;
        Ok(self.core.rel.grants_reaching(principal)?)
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
        self.core.admit(FrontDoorOp::Governance)?;
        Ok(self.core.rel.grant_stands(target, grant, purpose)?)
    }

    /// The grant id `label` names in this home; the same label always
    /// names the same grant, so installing it again replaces it.
    pub fn grant_id(&self, label: &[u8]) -> EntityId {
        worth_relational::grant_named(label)
    }

    /// Deactivates `principal`: from the next decision on it holds no
    /// right, whatever its grants say.
    pub fn deactivate_principal(&self, principal: PrincipalId) -> Result<(), Error> {
        self.change(|tx| tx.set_principal(principal, false))
    }

    /// Permanently attest that two registered principals share authorship.
    /// This changes author separation only. No grants or standing transfer.
    pub fn link_principals(&self, a: PrincipalId, b: PrincipalId) -> Result<(), Error> {
        self.change(|tx| tx.link_principals(a, b))
    }

    /// Audit all other identities linked to this author, transitively.
    pub fn linked_principals(&self, principal: PrincipalId) -> Result<Vec<PrincipalId>, Error> {
        self.core.admit(FrontDoorOp::Governance)?;
        Ok(self.core.rel.linked_principals(principal)?)
    }

    /// Requires `threshold` approvers from `group` for a `BranchGroups`
    /// quorum on `branch`, keeping every other group: one change, as
    /// [`GovernanceTx::add_approval_group`](crate::GovernanceTx::add_approval_group) makes it.
    pub fn add_approval_group(
        &self,
        branch: BranchId,
        group: EntityId,
        threshold: std::num::NonZeroU8,
    ) -> Result<(), Error> {
        self.change(|tx| tx.set_approval_group(branch, group, Some(threshold)))
    }

    /// Drops `group` from `branch`'s approval groups, keeping the rest; a
    /// branch left with none leaves its group quorum unmet.
    pub fn remove_approval_group(&self, branch: BranchId, group: EntityId) -> Result<(), Error> {
        self.change(|tx| tx.set_approval_group(branch, group, None))
    }

    /// The current group thresholds in group order.
    pub fn approval_groups(
        &self,
        branch: BranchId,
    ) -> Result<Vec<(EntityId, std::num::NonZeroU8)>, Error> {
        self.core.admit(FrontDoorOp::Governance)?;
        Ok(self.core.rel.approval_groups(branch)?)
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
    pub fn watch_postures(&self) -> Result<worth_signal::DeliveryCursor<PostureChange>, Error> {
        self.core.admit(FrontDoorOp::Governance)?;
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
        self.core.admit(FrontDoorOp::Governance)?;
        Ok(self.core.rel.activate_break_glass(request)?)
    }

    /// Every emergency elevation this home recorded, oldest first.
    pub fn break_glass_audits(&self) -> Result<Vec<BreakGlassAudit>, Error> {
        self.core.admit(FrontDoorOp::Governance)?;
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
