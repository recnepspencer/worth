//! An action previewed, never committed: admitted, written, fenced and
//! sealed exactly as [`super::act`] does one fresh attempt, every derived
//! output settled and every law, constraint and bound rule judged, then
//! inspected on the settled head in memory and dropped. Nothing reaches
//! the home: no WAL record, no LSN, no branch, no stored blob. A refusal
//! is the one the commit would have met. A preview may instead be kept
//! staged and published as settled, under an idempotency key too.

use std::marker::PhantomData;
use std::sync::Arc;

use worth_home::CommitPreview;
use worth_id::BranchId;
use worth_query_decl::lowering::ProgramScope;
use worth_relational::{ReadView, Reader};
use worth_value::Timestamp;

use super::action::{action_intent, ActionRun};
use super::{Acted, Draft, Repeat};
use crate::home::Core;
use crate::read::{PinnedSnapshot, PreviewSnapshot};
use crate::Error;

/// A settled, inspected preview ready to be published directly via
/// [`crate::Session::publish_preview`] without re-running settlement.
/// Dropping it writes nothing. A keyed run's holds its key until it is
/// published or dropped; only publishing it uses the key.
pub struct StagedPreview<P, W> {
    pub(super) core: Arc<Core>,
    pub(super) branch: BranchId,
    pub(super) actor: Reader,
    pub(super) preview: CommitPreview,
    pub(super) written: W,
    pub(super) views: Vec<ReadView>,
    pub(super) deadline: Option<Timestamp>,
    _program: PhantomData<fn() -> P>,
}

impl<P, W> StagedPreview<P, W> {
    /// What the preview's `write` closure answered.
    pub fn written(&self) -> &W {
        &self.written
    }

    pub fn branch(&self) -> BranchId {
        self.branch
    }
}

/// What [`crate::Session::prepare_preview`] came to.
pub enum PreparedPreview<P, W, R> {
    /// The action was drafted, settled once and inspected: `inspect`'s
    /// answer, and the settlement to publish.
    Settled(R, StagedPreview<P, W>),
    /// A keyed run its key answered without drafting anything, exactly as
    /// [`crate::Session::act`] answers it: replayed, in flight, a conflict,
    /// or withheld.
    Answered(Acted<W>),
}

impl<P, W, R> PreparedPreview<P, W, R> {
    /// The inspected answer and the settlement when this call drafted one;
    /// otherwise the error [`Acted::executed`] gives for what answered.
    pub fn settled(self) -> Result<(R, StagedPreview<P, W>), Error> {
        match self {
            Self::Settled(inspected, staged) => Ok((inspected, staged)),
            // A key never answers with an execution.
            Self::Answered(acted) => acted.executed().and(Err(Error::release_unavailable())),
        }
    }
}

impl<P, W, R> From<Acted<W>> for PreparedPreview<P, W, R> {
    fn from(acted: Acted<W>) -> Self {
        Self::Answered(acted)
    }
}

/// Where a staged run hands what it settled, instead of publishing it.
pub(crate) struct Staging<'a, W, T, E> {
    /// Answers the one settled attempt, given what its draft answered and
    /// the view its writes were judged through, before either is released.
    pub(super) settle: &'a mut Settle<'a, W, T, E>,
    /// Receives every view the answer rests on.
    pub(super) views: &'a mut Vec<ReadView>,
}

type Settle<'a, W, T, E> =
    dyn FnMut(&ActionRun<'_>, W, CommitPreview, &ReadView) -> Result<T, E> + 'a;

/// Drafts and settles admitted `action` once, under no key.
pub(super) fn fresh<P: ProgramScope, A, W, T, E: From<Error>>(
    core: &Arc<Core>,
    resources: &P::Resources,
    (branch, actor): (BranchId, Reader),
    action: &ActionRun<'_>,
    write: impl FnOnce(&mut Draft<'_, P, A>) -> Result<W, E>,
    staging: &mut Staging<'_, W, T, E>,
) -> Result<T, E> {
    let mut tx = core.open_tx(branch, actor)?;
    let view = tx.view().map_err(Error::from)?;
    let answer = action.release_after(core, Some(&view), || {
        let written = action.draft(core, (&mut tx, &view), resources, write)?;
        let preview = core.rel.preview_commit(tx).map_err(Error::from)?;
        (staging.settle)(action, written, preview, &view)
    })?;
    staging.views.push(view);
    Ok(answer)
}

/// What `inspect` reads of `preview`'s settled head, handed over only while
/// it may be released.
fn inspected<P, R>(
    core: &Arc<Core>,
    (action, actor): (&ActionRun<'_>, Reader),
    (preview, view): (&CommitPreview, &ReadView),
    inspect: impl FnOnce(&PreviewSnapshot<'_, P>) -> Result<R, Error>,
) -> Result<R, Error> {
    let settled = core.preview_view(preview, actor)?;
    let snapshot = PinnedSnapshot::previewed(
        (core, preview.blobs().clone()),
        settled,
        actor,
        worth_relational::AttemptScope::CommitPreview,
    );
    let answer = inspect(&PreviewSnapshot::lend(&snapshot));
    let deadline = action.deadline(&[view])?;
    snapshot.release_preview(preview, deadline, answer)
}

/// Previews action `A` on `subject` on `branch` for `actor`: `write`
/// drafts it, and `inspect` reads its settled head with what `write`
/// answered. What `inspect` answers, a refusal included, is handed over
/// only when every disclosure behind it may still be released, as a
/// committed action's would be: the attempt's own, and every row and edge
/// `inspect` observed on the settled head.
pub(crate) fn preview<P: ProgramScope, A: super::InstalledAction<P>, R>(
    core: &Arc<Core>,
    resources: &P::Resources,
    (branch, actor): (BranchId, Reader),
    mut run: super::Request<'_, A>,
    inspect: impl FnOnce(A::Output, &PreviewSnapshot<'_, P>) -> Result<R, Error>,
) -> Result<R, A::Refusal> {
    let declared = (A::ACTION, run.subject, action_intent::<A>(run.subject));
    let action = ActionRun::admit(
        core,
        (branch, actor),
        declared,
        run.proof,
        run.approved.map(|(p, _)| p),
        Repeat::Fresh,
    )?;
    let mut inspect = once(inspect);
    let mut settle = |action: &ActionRun<'_>, written, preview: CommitPreview, view: &ReadView| {
        let inspect = inspect().map_err(A::Refusal::from)?;
        inspected(core, (action, actor), (&preview, view), |head| {
            inspect(written, head)
        })
        .map_err(A::Refusal::from)
    };
    let staging = &mut Staging {
        settle: &mut settle,
        views: &mut Vec::new(),
    };
    fresh(
        core,
        resources,
        (branch, actor),
        &action,
        |draft: &mut Draft<'_, P, A>| run.apply::<P, A::Refusal>(draft, resources, |_| Ok(())),
        staging,
    )
}

/// Drafts, settles once, and inspects action `A` as [`preview`] does, under
/// `run`, keeping the settlement for [`super::publish_preview`] to land. It
/// passes the one write door, so a key already committed answers before
/// anything is drafted.
pub(crate) fn prepare_preview<P: ProgramScope, A: super::InstalledAction<P>, R>(
    core: &Arc<Core>,
    resources: &P::Resources,
    (branch, actor): (BranchId, Reader),
    mut run: super::Request<'_, A>,
    inspect: impl FnOnce(&A::Output, &PreviewSnapshot<'_, P>) -> Result<R, Error>,
) -> Result<PreparedPreview<P, A::Output, R>, A::Refusal> {
    let mut inspect = once(inspect);
    let mut settle = |action: &ActionRun<'_>, written, preview: CommitPreview, view: &ReadView| {
        let inspect = inspect().map_err(A::Refusal::from)?;
        let answer = inspected(core, (action, actor), (&preview, view), |head| {
            inspect(&written, head)
        })
        .map_err(A::Refusal::from)?;
        let staged = StagedPreview {
            core: core.clone(),
            branch,
            actor,
            preview,
            written,
            views: Vec::new(),
            deadline: action.deadline(&[view]).map_err(A::Refusal::from)?,
            _program: PhantomData,
        };
        Ok(PreparedPreview::Settled(answer, staged))
    };
    let mut views = Vec::with_capacity(2);
    let staging = Staging {
        settle: &mut settle,
        views: &mut views,
    };
    let subject = (run.subject, run.proof, None);
    let mut prepared: PreparedPreview<P, A::Output, R> = super::act::act(
        core,
        resources,
        (branch, actor),
        subject,
        run.approved,
        run.repeat,
        &mut |draft: &mut Draft<'_, P, A>| run.apply::<P, A::Refusal>(draft, resources, |_| Ok(())),
        Some(staging),
    )?;
    // Released through these; publishing releases through them again.
    if let PreparedPreview::Settled(_, staged) = &mut prepared {
        staged.views = views;
    }
    Ok(prepared)
}

/// `run` for the single call a staged attempt makes of it.
fn once<F>(run: F) -> impl FnMut() -> Result<F, Error> {
    let mut run = Some(run);
    move || run.take().ok_or(Error::release_unavailable())
}
