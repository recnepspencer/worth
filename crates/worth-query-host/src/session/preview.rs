//! The zero-write preview door, [`Session::preview`], and the staged
//! publication helper.

use worth_query_decl::lowering::{Action, Declares, Latest, ProgramScope, WorthAction};

use super::Session;
use crate::read::PreviewSnapshot;
use crate::write::{Acted, InstalledAction, PreparedPreview, Run, StagedPreview};
use crate::Error;

impl<P: ProgramScope> Session<P> {
    /// Runs installed declared action `A` on the session's branch without
    /// committing: drafts, settles every derived output and law, lends
    /// `inspect` a read-only [`PreviewSnapshot`], and drops the candidate.
    #[inline]
    pub fn preview<A: InstalledAction<P> + WorthAction<Basis = Latest>, R>(
        &self,
        run: Run<'_, A>,
        inspect: impl FnOnce(A::Output, &PreviewSnapshot<'_, P>) -> Result<R, Error>,
    ) -> Result<R, A::Refusal>
    where
        P: Declares<Action, A>,
    {
        let branch = self.branch()?;
        let resources = self.resources_ref()?;
        let request = run.resolve(&self.inner.core, branch, self.principal())?;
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
        run: Run<'_, A>,
        inspect: impl FnOnce(&A::Output, &PreviewSnapshot<'_, P>) -> Result<R, Error>,
    ) -> Result<PreparedPreview<P, A::Output, R>, A::Refusal>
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
            run.resolve(&self.inner.core, branch, self.principal())?,
            inspect,
        )
    }

    /// Publishes an inspected [`StagedPreview`] without re-running settlement.
    #[inline]
    pub fn publish_preview<W>(&self, staged: StagedPreview<P, W>) -> Result<Acted<W>, Error> {
        crate::write::publish_preview(&self.inner.core, self.inner.actor, staged)
    }
}
