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
use crate::read::PinnedSnapshot;
use crate::Error;

/// Previews action `A` on `subject` on `branch` for `actor`: `write`
/// drafts it, and `inspect` reads its settled head with what `write`
/// answered. The answer is handed over only when the action's own
/// disclosures may still be released, as a committed one's would be.
pub(crate) fn preview<P, A: WorthAction, W, R>(
    core: &Arc<Core>,
    (branch, actor): (BranchId, Reader),
    (subject, proof): (EntityId, Option<&FreshAuthProof>),
    write: impl FnOnce(&mut Draft<'_, P, A>) -> Result<W, Error>,
    inspect: impl FnOnce(W, &PinnedSnapshot<P>) -> Result<R, Error>,
) -> Result<R, Error> {
    let declared = (A::ACTION, subject, action_intent::<A>(subject));
    let action = ActionRun::admit(core, (branch, actor), declared, proof, None, Run::Fresh)?;
    let mut tx = core.open_tx(branch, actor, FrontDoorOp::Act)?;
    action.seal(&mut tx)?;
    let (written, log, view) = super::write_in(core, &mut tx, Some(action.decl()), write)?;
    action.fence(&mut tx, actor.principal())?;
    super::note(core, &mut tx, actor.principal(), log.summary)?;
    let preview = core.rel.preview_commit(tx)?;
    let settled = core.preview_view(&preview, actor)?;
    let snapshot = PinnedSnapshot::previewed((core, preview.blobs().clone()), settled, actor);
    let answer = inspect(written, &snapshot)?;
    match action.releases(core, Some(&view)) {
        true => Ok(answer),
        false => Err(Error::ReleaseUnavailable),
    }
}
