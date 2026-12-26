//! Standing an action decides on, a principal's, a grant's and an effect's,
//! read through the attempt's own read set: a commit that changes one
//! meanwhile runs the action again on what it changed to.

use worth_authz::{GrantTarget, PurposeId};
use worth_id::{BranchId, EntityId};

use super::Draft;
use crate::{Error, PrincipalId};

impl<P, A> Draft<'_, P, A> {
    /// Refuses unless `principal` is active as committed when the attempt
    /// began ([`worth_authz::Error::PrincipalInactive`]).
    pub fn require_principal_active(&mut self, principal: PrincipalId) -> Result<(), Error> {
        Ok(self.tx.require_principal_active(principal)?)
    }

    /// The principal `key` names, refused unless it is active.
    pub fn require_principal_key_active(&mut self, key: &[u8]) -> Result<PrincipalId, Error> {
        let principal = self.core.lowered.schema.principal_named(key);
        self.require_principal_active(principal)?;
        Ok(principal)
    }

    /// Refuses unless grant `grant` on `target`, held by `subject`, stands
    /// now for `purpose`, and again if it lapses before the commit seals.
    pub fn require_grant_stands(
        &mut self,
        subject: PrincipalId,
        target: GrantTarget,
        grant: EntityId,
        purpose: Option<PurposeId>,
    ) -> Result<(), Error> {
        let now = self.core.now()?;
        Ok(self
            .tx
            .require_grant_stands((target, grant), subject, now, purpose)?)
    }

    /// The authenticated principal on whose authority this attempt runs.
    pub fn principal(&self) -> PrincipalId {
        self.view.audience().principal()
    }

    /// Require every attachment so far to come from this principal's
    /// supplied tickets, releasing unused finished uploads on publication.
    pub fn settle_uploads(&mut self, tickets: &[crate::StagedBlobId]) -> Result<(), Error> {
        Ok(self.tx.settle_uploads(tickets)?)
    }

    /// Branch and zero-based position of the next dispatch in this commit.
    pub fn effect_origin(&self) -> (BranchId, u64) {
        self.tx.effect_origin()
    }

    /// Refuses a dispatch after its issuing line was rewound or lost.
    /// Returns the claim generation tracked through this commit.
    pub fn require_current_effect(&mut self, effect: u64, origin: BranchId) -> Result<u64, Error> {
        let actor = self.view.audience();
        Ok(self.tx.require_effect_access(
            effect,
            origin,
            actor.principal(),
            actor.purpose(),
            self.core.now()?,
        )?)
    }
}
