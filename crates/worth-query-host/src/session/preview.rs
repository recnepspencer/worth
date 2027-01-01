//! The zero-write preview door, [`Session::preview`], and the staged
//! publication helper.

use worth_query_decl::lowering::{Action, Declares, Latest, ProgramScope, WorthAction};

use super::Session;
use crate::read::PreviewSnapshot;
use crate::write::{InstalledAction, Plan, PreparedPreview, StagedPreview};
use crate::Error;

impl<P: ProgramScope> Session<P> {
    /// Runs installed declared action `A` on the session's branch without
    /// committing: drafts, settles every derived output and law, lends
    /// `inspect` a read-only [`PreviewSnapshot`], and drops the candidate.
    #[inline]
    pub fn preview<A: InstalledAction<P> + WorthAction<Basis = Latest>, R>(
        &self,
        input: A,
        inspect: impl FnOnce(A::Made, &PreviewSnapshot<'_, P>) -> Result<R, Error>,
    ) -> Result<R, A::Refusal>
    where
        P: Declares<Action, A>,
    {
        let plan = Plan::installed::<P>(
            self.program().name(),
            self.branch()?,
            self.principal(),
            input,
            None,
        )?;
        self.preview_plan(&plan, None, inspect)
    }
    /// Inspect precisely the operation covered by a step-up proof without spending it.
    pub fn preview_plan<A: InstalledAction<P, Basis = Latest>, R>(
        &self,
        plan: &Plan<A>,
        proof: Option<&crate::FreshAuthProof>,
        inspect: impl FnOnce(A::Made, &PreviewSnapshot<'_, P>) -> Result<R, Error>,
    ) -> Result<R, A::Refusal>
    where
        P: Declares<Action, A>,
    {
        let branch = self.branch()?;
        let resources = self.resources_ref()?;
        let request = plan.resolve(self.program().name(), branch, proof)?;
        let target = (branch, self.inner.actor);
        crate::write::preview(&self.inner.core, resources, target, request, inspect)
    }

    /// Stages `run` for read-only inspection before publication. Consume the
    /// returned [`StagedPreview`] with [`Self::publish_preview`] to publish
    /// without re-running settlement if neither head, authority, nor policy
    /// has moved.
    #[inline]
    pub fn prepare_preview<A: InstalledAction<P> + WorthAction<Basis = Latest>, R>(
        &self,
        plan: &Plan<A>,
        proof: Option<&crate::FreshAuthProof>,
        inspect: impl FnOnce(&A::Made, &PreviewSnapshot<'_, P>) -> Result<R, Error>,
    ) -> Result<PreparedPreview<P, A::Made, R>, A::Refusal>
    where
        P: Declares<Action, A>,
    {
        let branch = self.branch()?;
        let resources = self.resources_ref()?;
        let target = (branch, self.inner.actor);
        crate::write::prepare_preview(
            &self.inner.core,
            resources,
            target,
            plan.resolve(self.program().name(), branch, proof)?,
            inspect,
        )
    }

    /// Publishes an inspected [`StagedPreview`] without re-running settlement.
    #[inline]
    pub fn publish_preview<W>(&self, staged: StagedPreview<P, W>) -> Result<W, Error> {
        let (made, receipt) =
            crate::write::publish_preview(&self.inner.core, self.inner.actor, staged)?;
        self.observe(receipt);
        Ok(made)
    }
}
