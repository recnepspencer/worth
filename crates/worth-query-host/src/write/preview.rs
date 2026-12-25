//! An action previewed, never committed: admitted, written, fenced and
//! sealed exactly as [`super::act`] does one fresh attempt, every derived
//! output settled and every law, constraint and bound rule judged, then
//! inspected on the settled head in memory and dropped. Nothing reaches
//! the home: no WAL record, no LSN, no branch, no stored blob. A refusal
//! is the one the commit would have met.

use std::marker::PhantomData;
use std::sync::Arc;

use worth_authz::FreshAuthProof;
use worth_home::CommitPreview;
use worth_id::{BranchId, EntityId};
use worth_query_decl::WorthAction;
use worth_relational::{ReadView, Reader};
use worth_value::Timestamp;

use super::action::{action_intent, ActionRun};
use super::{Draft, Run};
use crate::home::Core;
use crate::lifecycle::FrontDoorOp;
use crate::read::{PinnedSnapshot, PreviewSnapshot};
use crate::Error;

/// A settled, inspected preview ready to be published directly via
/// [`crate::Session::publish_preview`] without re-running settlement.
/// Dropping it writes nothing.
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

/// Previews action `A` on `subject` on `branch` for `actor`: `write`
/// drafts it, and `inspect` reads its settled head with what `write`
/// answered. What `inspect` answers, a refusal included, is handed over
/// only when every disclosure behind it may still be released, as a
/// committed action's would be: the attempt's own, and every row and edge
/// `inspect` observed on the settled head.
pub(crate) fn preview<P, A: WorthAction, W, R>(
    core: &Arc<Core>,
    (branch, actor): (BranchId, Reader),
    (subject, proof): (EntityId, Option<&FreshAuthProof>),
    write: impl FnOnce(&mut Draft<'_, P, A>) -> Result<W, Error>,
    inspect: impl FnOnce(W, &PreviewSnapshot<'_, P>) -> Result<R, Error>,
) -> Result<R, Error> {
    let declared = (A::ACTION, subject, action_intent::<A>(subject));
    let action = ActionRun::admit(core, (branch, actor), declared, proof, None, Run::Fresh)?;
    let mut tx = core.open_tx(branch, actor, FrontDoorOp::Act)?;
    let view = tx.view()?;
    action.release_after(core, Some(&view), || {
        action.seal(core, &mut tx)?;
        let (written, log) = super::write_in(core, (&mut tx, &view), Some(action.decl()), write)?;
        action.fence(&mut tx, actor.principal())?;
        super::note(core, &mut tx, actor.principal(), log.summary)?;
        let preview = core.rel.preview_commit(tx)?;
        let settled = core.preview_view(&preview, actor)?;
        let snapshot = PinnedSnapshot::previewed((core, preview.blobs().clone()), settled, actor);
        let answer = inspect(written, &PreviewSnapshot::lend(&snapshot));
        let deadline = action.deadline(&[&view])?;
        snapshot.release_preview(&preview, deadline, answer)
    })
}

/// Drafts, settles once, and inspects action `A` as [`preview`] does, returning
/// both `inspect`'s answer and a [`StagedPreview`] that
/// [`super::publish_preview`] can land directly without re-running settlement.
pub(crate) fn prepare_preview<P, A: WorthAction, W, R>(
    core: &Arc<Core>,
    (branch, actor): (BranchId, Reader),
    (subject, proof): (EntityId, Option<&FreshAuthProof>),
    write: impl FnOnce(&mut Draft<'_, P, A>) -> Result<W, Error>,
    inspect: impl FnOnce(&W, &PreviewSnapshot<'_, P>) -> Result<R, Error>,
) -> Result<(R, StagedPreview<P, W>), Error> {
    let declared = (A::ACTION, subject, action_intent::<A>(subject));
    let action = ActionRun::admit(core, (branch, actor), declared, proof, None, Run::Fresh)?;
    let mut tx = core.open_tx(branch, actor, FrontDoorOp::Act)?;
    let view = tx.view()?;
    let (inspected, written, preview, deadline) =
        action.release_after(core, Some(&view), || {
            action.seal(core, &mut tx)?;
            let (written, log) =
                super::write_in(core, (&mut tx, &view), Some(action.decl()), write)?;
            action.fence(&mut tx, actor.principal())?;
            super::note(core, &mut tx, actor.principal(), log.summary)?;
            let preview = core.rel.preview_commit(tx)?;
            let settled = core.preview_view(&preview, actor)?;
            let snapshot =
                PinnedSnapshot::previewed((core, preview.blobs().clone()), settled, actor);
            let answer = inspect(&written, &PreviewSnapshot::lend(&snapshot));
            let deadline = action.deadline(&[&view])?;
            let inspected = snapshot.release_preview(&preview, deadline, answer)?;
            Ok::<_, Error>((inspected, written, preview, deadline))
        })?;
    let mut views = Vec::with_capacity(2);
    if let Some(admitted) = action.into_view() {
        views.push(admitted);
    }
    views.push(view);
    Ok((
        inspected,
        StagedPreview {
            core: core.clone(),
            branch,
            actor,
            preview,
            written,
            views,
            deadline,
            _program: PhantomData,
        },
    ))
}
