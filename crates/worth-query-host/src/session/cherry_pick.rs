//! A clean first-parent replay has a single candidate and no choices.
use super::SessionBranches;
use crate::home::Core;
use crate::read::{PinnedSnapshot, PreviewSnapshot};
use crate::{CommitId, Error, Receipt};
use std::marker::PhantomData;
use std::sync::{Arc, Weak};
use worth_home::{CommitPreview, ReleaseFence, ReplayAs};
use worth_query_decl::{Ability, WorthProgram};
use worth_relational::{Error::MergePlanChanged, Reader};

/// A settled pick held privately until inspection. Drop it to cancel.
#[must_use]
pub struct CherryPickReview<P: WorthProgram> {
    core: Weak<Core>,
    reader: Reader,
    shown: CommitPreview,
    program: PhantomData<fn(P) -> P>,
}

/// A single-use pick bound to its Home, reader, purpose and reviewed heads.
#[must_use]
pub struct InspectedCherryPick<P: WorthProgram> {
    shown: CommitPreview,
    program: PhantomData<fn(P) -> P>,
}

impl<P: WorthProgram> SessionBranches<'_, P> {
    /// Settle the selected first-parent delta on this branch, requiring
    /// full disclosure on both histories. Conflicts refuse the whole pick.
    ///
    /// ```
    /// # use worth_query_decl::WorthProgram;
    /// # use worth_query_host::{Session, CommitId, Receipt, Error, PreviewSnapshot};
    /// fn pick<P: WorthProgram>(
    ///     s: &Session<P>, selected: CommitId,
    ///     clear: impl FnOnce(&PreviewSnapshot<'_, P>) -> Result<bool, Error>,
    /// ) -> Result<Option<Receipt>, Error> {
    ///     let branches = s.branches();
    ///     let (shown, approved) = branches.review_cherry_pick(selected)?.inspect(clear)?;
    ///     if !approved { return Ok(None) }
    ///     branches.land_cherry_pick(shown).map(Some)
    /// }
    /// ```
    pub fn review_cherry_pick(&self, selected: CommitId) -> Result<CherryPickReview<P>, Error> {
        let target = self.session.branch()?;
        self.require(target, Ability::Commit)?;
        let source = self.session.inner.source_of(target, selected, true)?;
        let core = &self.session.inner.core;
        let actor = self.session.reader();
        let shown = core.rel.review_cherry_pick(
            target,
            selected,
            ReplayAs { actor, source },
            Some(&mut |tx| crate::write::note(core, tx, actor.principal(), None)),
        )?;
        Ok(CherryPickReview {
            core: Arc::downgrade(core),
            reader: actor,
            shown,
            program: PhantomData,
        })
    }

    /// Publish exactly the inspected pick. Any target movement requires a
    /// fresh review. A direct-write ban still requires an approved merge.
    pub fn land_cherry_pick(&self, shown: InspectedCherryPick<P>) -> Result<Receipt, Error> {
        self.core().require_open()?;
        Ok(self.core().rel.land_cherry_pick(
            self.session.branch()?,
            self.session.reader(),
            shown.shown,
        )?)
    }
}

impl<P: WorthProgram> CherryPickReview<P> {
    /// Lend the unpublished snapshot for queries and producers. An error
    /// discards the candidate. Drop the returned handle to decline it.
    pub fn inspect<R>(
        self,
        read: impl FnOnce(&PreviewSnapshot<'_, P>) -> Result<R, Error>,
    ) -> Result<(InspectedCherryPick<P>, R), Error> {
        let core = self.core.upgrade().ok_or(MergePlanChanged)?;
        core.require_open()?;
        // The caller could have held this review across a revocation.
        // Check both histories before lending rows and again on release.
        let fence = ReleaseFence::Settled(&self.shown, &[], &[]);
        core.release_after(fence, None, || Ok::<_, Error>(()))?;
        let answer = PinnedSnapshot::inspect_preview(&core, &self.shown, self.reader, read)?;
        Ok((
            InspectedCherryPick {
                shown: self.shown,
                program: PhantomData,
            },
            answer,
        ))
    }
}
