//! An action previewed, never committed: admitted, written, fenced and
//! sealed exactly as [`super::act`] does one fresh attempt, every derived
//! output settled and every law, constraint and bound rule judged, then
//! inspected on the settled head in memory and dropped. Nothing reaches
//! the home: no WAL record, no LSN, no branch, no stored blob. A refusal
//! is the one the commit would have met. A preview may instead be kept
//! staged and published as settled, under an idempotency key too.

use std::marker::PhantomData;
use std::sync::Arc;

use worth_authz::FreshAuthProof;
use worth_home::{CommitPreview, KeyedPreview};
use worth_id::{BranchId, EntityId};
use worth_query_decl::WorthAction;
use worth_relational::{ReadView, Reader, Tx};
use worth_value::Timestamp;

use super::action::{action_intent, ActionRun};
use super::keyed::{self, Refused, RunKey};
use super::{Acted, Draft, Run};
use crate::home::Core;
use crate::lifecycle::FrontDoorOp;
use crate::read::{PinnedSnapshot, PreviewSnapshot};
use crate::Error;

/// A settled, inspected preview ready to be published directly via
/// [`crate::Session::publish_preview`] without re-running settlement.
/// Dropping it writes nothing. A keyed run's keeps its key claimed until it
/// is published or dropped; only publishing it uses the key.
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
            Self::Answered(acted) => acted.executed().and(Err(Error::ReleaseUnavailable)),
        }
    }
}

/// How a preparation's one attempt opens: on its own transaction, or on
/// the one the keyed run opens once its key is decided.
enum Opened {
    Fresh(Box<Tx>, ReadView),
    Keyed(RunKey, [u8; 32]),
}

/// Drafts admitted `action` in `tx` as a commit would, its writes judged
/// through `view`, the transaction's own.
fn draft<P, A: WorthAction, W>(
    core: &Arc<Core>,
    (action, actor): (&ActionRun, Reader),
    (tx, view): (&mut Tx, &ReadView),
    write: impl FnOnce(&mut Draft<'_, P, A>) -> Result<W, Error>,
) -> Result<W, Error> {
    let (written, log) = super::write_in(core, (&mut *tx, view), Some(action.decl()), write)?;
    action.fence(tx, actor.principal())?;
    super::note(core, tx, actor.principal(), log.summary)?;
    Ok(written)
}

/// What `inspect` reads of `preview`'s settled head, handed over only while
/// it may be released.
fn inspected<P, R>(
    core: &Arc<Core>,
    (action, actor): (&ActionRun, Reader),
    (preview, view): (&CommitPreview, &ReadView),
    inspect: impl FnOnce(&PreviewSnapshot<'_, P>) -> Result<R, Error>,
) -> Result<R, Error> {
    let settled = core.preview_view(preview, actor)?;
    let snapshot = PinnedSnapshot::previewed((core, preview.blobs().clone()), settled, actor);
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
        let written = draft(core, (&action, actor), (&mut tx, &view), write)?;
        let preview = core.rel.preview_commit(tx)?;
        inspected(core, (&action, actor), (&preview, &view), |head| {
            inspect(written, head)
        })
    })
}

/// Decides `run`'s key, then drafts, settles once, and inspects action `A`
/// as [`preview`] does, keeping the settlement for [`super::publish_preview`]
/// to land. A key already committed answers here, before anything is
/// drafted, so a retry never depends on its draft still being admitted.
pub(crate) fn prepare_preview<P, A: WorthAction, W, R>(
    core: &Arc<Core>,
    (branch, actor): (BranchId, Reader),
    (run, subject, proof): (Run, EntityId, Option<&FreshAuthProof>),
    write: impl FnOnce(&mut Draft<'_, P, A>) -> Result<W, Error>,
    inspect: impl FnOnce(&W, &PreviewSnapshot<'_, P>) -> Result<R, Error>,
) -> Result<PreparedPreview<P, W, R>, Error> {
    let intent = action_intent::<A>(subject);
    let declared = (A::ACTION, subject, intent);
    let action = ActionRun::admit(core, (branch, actor), declared, proof, None, run)?;
    let opened = match run {
        Run::Fresh => {
            let tx = core.open_tx(branch, actor, FrontDoorOp::Act)?;
            let view = tx.view()?;
            Opened::Fresh(Box::new(tx), view)
        }
        Run::Keyed { key, request } => Opened::Keyed(key, keyed::bound(intent, request)),
    };
    // The view the draft was judged through, once one ran.
    let mut basis = None;
    let prepare = || -> Result<_, Refused<Error>> {
        let (written, preview) = match opened {
            Opened::Fresh(mut tx, view) => {
                let view = basis.insert(view);
                let written = draft(core, (&action, actor), (&mut tx, view), write)
                    .map_err(Refused::Caller)?;
                (written, core.rel.preview_commit(*tx)?)
            }
            Opened::Keyed(key, request) => {
                let run = keyed::keyed_run(core, (branch, actor), (key, request), &action)?;
                let prepared = core.rel.preview_with_key(run, |tx| {
                    tx.set_gate_purpose(actor.purpose());
                    let view = basis.insert(tx.view()?);
                    draft(core, (&action, actor), (tx, view), write).map_err(Refused::Caller)
                })?;
                match prepared {
                    KeyedPreview::Settled(written, preview) => (written, *preview),
                    KeyedPreview::Answered(outcome) => {
                        // The key answered, so no commit of this call is told.
                        let acted = keyed::answered(core, (branch, actor), outcome, 0)?;
                        return Ok(Err(acted));
                    }
                }
            }
        };
        let view = basis.as_ref().ok_or(Error::ReleaseUnavailable)?;
        let seen = (&preview, view);
        let answer = inspected(core, (&action, actor), seen, |head| inspect(&written, head))
            .map_err(Refused::Caller)?;
        Ok(Ok((answer, written, preview)))
    };
    let prepared = match prepare() {
        // A failed home refuses every caller alike: told without a release.
        Err(Refused::Home(error)) if error.is_fatal() => return Err(error.into()),
        prepared => prepared.map_err(Refused::raised),
    };
    let released = action.release_after(core, basis.as_ref(), || Ok(prepared));
    let prepared = match (released, run) {
        (Ok(prepared), _) => prepared?,
        // Whether the key was ever used is never told.
        (Err(_), Run::Keyed { .. }) => Err(Acted::Withheld),
        (Err(withheld), Run::Fresh) => return Err(withheld),
    };
    Ok(match prepared {
        Ok((answer, written, preview)) => {
            let staged = StagedPreview {
                core: core.clone(),
                branch,
                actor,
                deadline: action.deadline(basis.as_ref().as_slice())?,
                preview,
                written,
                views: action.into_view().into_iter().chain(basis).collect(),
                _program: PhantomData,
            };
            PreparedPreview::Settled(answer, staged)
        }
        Err(acted) => PreparedPreview::Answered(acted),
    })
}
