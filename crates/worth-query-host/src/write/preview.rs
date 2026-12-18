//! An action previewed, never committed: admitted, written, fenced and
//! sealed exactly as [`super::act`] does one fresh attempt, every derived
//! output settled and every law, constraint and bound rule judged, then
//! inspected on the settled head in memory and dropped. Nothing reaches
//! the home: no WAL record, no LSN, no branch, no stored blob. A refusal
//! is the one the commit would have met.

use std::sync::Arc;

use worth_authz::FreshAuthProof;
use worth_id::{BranchId, EntityId};
use worth_query_decl::WorthAction;
use worth_relational::Reader;

use super::action::{action_intent, ActionRun};
use super::{Draft, Run};
use crate::home::Core;
use crate::lifecycle::FrontDoorOp;
use crate::read::{PinnedSnapshot, PreviewSnapshot};
use crate::Error;
use worth_home::ReleaseFence;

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
        // The settled head is never refenced: its one view holds every row
        // and edge `inspect` was disclosed, released to the same deadline.
        let seen = snapshot.pinned().view()?;
        let deadline = action.deadline(&[&view])?;
        core.release_after(ReleaseFence::Settled(&preview, &[&*seen]), deadline, || {
            answer
        })
    })
}
