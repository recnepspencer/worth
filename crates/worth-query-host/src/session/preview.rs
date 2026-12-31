//! The zero-write preview door, [`Session::preview`], and the staged
//! publication helper exposed through `worth-query-ops`.

use worth_query_decl::lowering::{Action, Declares, Latest, WorthAction, WorthRow};

use super::Session;
use crate::read::PreviewSnapshot;
use crate::write::{Acted, Draft, PreparedPreview, Run, StagedPreview};
use crate::Error;

impl<P> Session<P> {
    /// Runs declared action `A` on the session's branch without committing:
    /// drafts, settles every derived output and law, lends `inspect` a
    /// [`PreviewSnapshot`], and drops the candidate.
    #[inline]
    pub fn preview<A: WorthAction<Basis = Latest> + WorthRow, W, R>(
        &self,
        run: Run<'_, A>,
        write: impl FnOnce(&mut Draft<'_, P, A>, &A) -> Result<W, Error>,
        inspect: impl FnOnce(W, &PreviewSnapshot<'_, P>) -> Result<R, Error>,
    ) -> Result<R, Error>
    where
        P: Declares<Action, A>,
    {
        let branch = self.branch()?;
        let request = run.resolve(branch)?;
        let target = (branch, self.inner.actor);
        crate::write::preview(
            &self.inner.core,
            target,
            (request.subject, request.proof),
            |draft| write(draft, &request.input),
            inspect,
        )
    }

    /// Stages `run` for inspection before publication. Consume the returned
    /// [`StagedPreview`] with [`Self::publish_preview`] to publish without
    /// re-running settlement if neither head, authority, nor policy has moved.
    #[inline]
    pub fn prepare_preview<
        A: WorthAction<Basis = worth_query_decl::lowering::Latest>
            + worth_query_decl::lowering::WorthRow,
        W,
        R,
    >(
        &self,
        run: Run<'_, A>,
        write: impl FnOnce(&mut Draft<'_, P, A>, &A) -> Result<W, Error>,
        inspect: impl FnOnce(&W, &PreviewSnapshot<'_, P>) -> Result<R, Error>,
    ) -> Result<PreparedPreview<P, W, R>, Error>
    where
        P: Declares<Action, A>,
    {
        let target = (self.branch()?, self.inner.actor);
        crate::write::prepare_preview(
            &self.inner.core,
            target,
            run.resolve(target.0)?,
            write,
            inspect,
        )
    }

    /// Publishes an inspected [`StagedPreview`] without re-running settlement.
    #[inline]
    pub fn publish_preview<W>(&self, staged: StagedPreview<P, W>) -> Result<Acted<W>, Error> {
        crate::write::publish_preview(&self.inner.core, self.inner.actor, staged)
    }
}
