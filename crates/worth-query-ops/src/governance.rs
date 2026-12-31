//! Home-wide governance plane: principals, grants, branch protection,
//! posture watches and break-glass emergency elevation.

use std::sync::Arc;

use worth_authz::{BranchProtection, GrantTarget, PrincipalStatus, PurposeId};
use worth_home::{AuditEffect, BreakGlassAudit, BreakGlassRequest, Elevation, PostureChange};
use worth_id::{BranchId, EntityId};
use worth_query_host::Error;
use worth_query_runtime::Core;
use worth_relational::{Sharing, Tx};

/// Governance of one home.
pub struct Governance<'h> {
    core: &'h Arc<Core>,
}

impl<'h> Governance<'h> {
    pub(crate) fn new(core: &'h Arc<Core>) -> Self {
        Self { core }
    }

    fn change(
        &self,
        write: impl Fn(&mut Tx) -> Result<(), worth_relational::Error>,
    ) -> Result<(), Error> {
        self.core
            .govern_raw(|tx| write(tx).map_err(Error::from))
            .map(drop)
    }

    /// The principal `key` names and its standing: `Unknown` when it was
    /// never registered, `Suspended` once deactivated.
    pub fn find_principal(&self, key: &[u8]) -> Result<(EntityId, PrincipalStatus), Error> {
        let principal = self.core.lowered.schema().principal_named(key);
        Ok((principal, self.principal_status(principal)?))
    }

    /// `principal`'s standing as the home's rows hold it.
    pub fn principal_status(&self, principal: EntityId) -> Result<PrincipalStatus, Error> {
        self.core.require_open()?;
        Ok(self.core.rel.principal_status(principal)?)
    }

    /// Whether grant `grant` on `target` stands at the home's clock for
    /// `purpose`.
    pub fn grant_stands(
        &self,
        target: GrantTarget,
        grant: EntityId,
        purpose: Option<PurposeId>,
    ) -> Result<bool, Error> {
        self.core.require_open()?;
        Ok(self.core.rel.grant_stands(target, grant, purpose)?)
    }

    /// Deactivates `principal`: from the next decision on it holds no right.
    pub fn deactivate_principal(&self, principal: EntityId) -> Result<(), Error> {
        self.change(|tx| tx.set_principal(principal, false))
    }

    /// Shares `branch` under `protection`.
    pub fn protect(&self, branch: BranchId, protection: BranchProtection) -> Result<(), Error> {
        self.core.require_open()?;
        let shared = Sharing::Shared(protection);
        self.core.rel.set_sharing(branch, shared, None)?;
        Ok(())
    }

    /// A watch told of each change that may have moved some principal's
    /// disclosure posture.
    pub fn watch_postures(&self) -> Result<worth_signal::DeliveryCursor<PostureChange>, Error> {
        self.core.require_open()?;
        Ok(self.core.rel.watch_posture())
    }

    /// Emergency elevation on `MAIN`.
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

    /// `branch`'s protection as the program's policies enforce what its home row holds.
    pub fn protection(&self, branch: BranchId) -> Result<BranchProtection, Error> {
        Ok(self.core.rel.protection(branch)?)
    }
}
