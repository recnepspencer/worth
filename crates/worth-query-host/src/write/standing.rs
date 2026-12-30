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
    #[inline]
    pub fn require_principal_active(&mut self, principal: PrincipalId) -> Result<(), Error> {
        self.inner.require_principal_active(principal)
    }

    /// The principal `key` names, refused unless it is active.
    #[inline]
    pub fn require_principal_key_active(&mut self, key: &[u8]) -> Result<PrincipalId, Error> {
        self.inner.require_principal_key_active(key)
    }

    /// Refuses unless grant `grant` on `target`, held by `subject`, stands
    /// now for `purpose`, and again if it lapses before the commit seals.
    #[inline]
    pub fn require_grant_stands(
        &mut self,
        subject: PrincipalId,
        target: GrantTarget,
        grant: EntityId,
        purpose: Option<PurposeId>,
    ) -> Result<(), Error> {
        self.inner
            .require_grant_stands(subject, target, grant, purpose)
    }

    /// The authenticated principal on whose authority this attempt runs.
    #[inline]
    pub fn principal(&self) -> PrincipalId {
        self.inner.principal()
    }
}

impl<P: worth_query_decl::WorthProgram, A> Draft<'_, P, A> {
    /// Require every attachment so far to come from this principal's
    /// supplied tickets, releasing unused finished uploads on publication.
    #[inline]
    pub fn settle_uploads(&mut self, tickets: &[crate::StagedBlobId]) -> Result<(), Error> {
        self.inner.settle_uploads(tickets)
    }

    pub(crate) fn admission_work(&self) -> crate::Work {
        self.inner.core.admission_work()
    }

    /// The asking row for the next dispatch. Distinct action births and
    /// separate ordinals in the same action are independent of input bytes.
    pub fn effect_row(&self) -> ([u8; 32], Option<PurposeId>, crate::CommitId) {
        let (_, ordinal) = self.effect_origin();
        let row = worth_id::Derivation::new(worth_id::Domain::Effect)
            .fixed(b"worth.effect.row\0")
            .fixed(&self.inner.tx.distinction())
            .u64(u64::from(self.inner.core.rel.epoch().get()))
            .u64(ordinal)
            .finish();
        (
            row,
            self.inner.view.audience().purpose(),
            self.inner.tx.base_head(),
        )
    }

    /// Judge the question inside this attempt, retaining its origin for
    /// retry and its audience for the final publication fence.
    pub fn require_effect_question(
        &mut self,
        question: crate::EffectQuestion,
    ) -> Result<(), Error> {
        let core = self.inner.core;
        let fence = self
            .inner
            .tx
            .effect_fence(question, core.now()?, &core.admission_work())?;
        self.inner.tx.require_effect_fence(fence);
        Ok(())
    }

    /// Branch and zero-based position of the next dispatch in this commit.
    #[inline]
    pub fn effect_origin(&self) -> (BranchId, u64) {
        self.inner.effect_origin()
    }

    /// Refuses a dispatch after its issuing line was rewound or lost.
    /// Returns the claim generation tracked through this commit.
    #[inline]
    pub fn require_current_effect(&mut self, effect: u64, origin: BranchId) -> Result<u64, Error> {
        self.inner.require_current_effect(effect, origin)
    }
}

impl crate::write::DraftCore<'_> {
    pub(super) fn require_principal_active(&mut self, principal: PrincipalId) -> Result<(), Error> {
        Ok(self.tx.require_principal_active(principal)?)
    }

    pub(super) fn require_principal_key_active(
        &mut self,
        key: &[u8],
    ) -> Result<PrincipalId, Error> {
        let principal = self.core.lowered.schema.principal_named(key);
        self.require_principal_active(principal)?;
        Ok(principal)
    }

    pub(super) fn require_grant_stands(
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

    pub(super) fn principal(&self) -> PrincipalId {
        self.view.audience().principal()
    }

    pub(super) fn settle_uploads(&mut self, tickets: &[crate::StagedBlobId]) -> Result<(), Error> {
        Ok(self.tx.settle_uploads(tickets)?)
    }

    pub(super) fn effect_origin(&self) -> (BranchId, u64) {
        self.tx.effect_origin()
    }

    pub(super) fn require_current_effect(
        &mut self,
        effect: u64,
        origin: BranchId,
    ) -> Result<u64, Error> {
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
