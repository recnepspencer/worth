//! The one write door: `session.act::<A, _>(run, subject, proof, |d| ..)`.
//! An action is admitted once (its effect posture on the branch, the
//! ability it requires on its subject, then the step-up it demands), and
//! each attempt opens a transaction on the branch head, runs the action's
//! writes, decides the required ability again through the transaction,
//! spends the admitted proof and notes the commit's account. The spine
//! rebases a commit onto a head that moved meanwhile while every row it
//! read stayed as it read it; a commit that moved one runs the writes
//! again on the new head. The session never holds a lock across the
//! caller's closure.

use std::sync::Arc;

use worth_authz::FreshAuthProof;
use worth_id::{BranchId, EntityId};
use worth_query_decl::WorthAction;
use worth_relational::{
    ActionPlan, CommitKind, CommitOutcome, ConflictReason, ExpectedHeadToken, Reader, Receipt,
};

use super::action::{action_intent, ActionRun};
use super::{keyed, Acted, Committed, Draft, Run};
use crate::diagnostics::TransactionKind;
use crate::home::Core;
use crate::lifecycle::FrontDoorOp;
use crate::Error;

/// How many times a fresh run writes before it gives up on a contended
/// head.
const ATTEMPTS: u8 = 8;

pub(crate) enum ActionMode {
    Run(Run),
    Expected(ExpectedHeadToken),
}

/// Runs action `A` on `subject` on `branch` for `actor`, as `run` says;
/// a refusal `write` raises lands nothing and is answered as raised.
pub(crate) fn act<P, A: WorthAction, R, E: From<Error>>(
    core: &Arc<Core>,
    (branch, actor): (BranchId, Reader),
    (subject, proof): (EntityId, Option<&FreshAuthProof>),
    approved: Option<(ActionPlan, [u8; 32])>,
    run: ActionMode,
    write: impl FnMut(&mut Draft<'_, P, A>) -> Result<R, E>,
) -> Result<Acted<R>, E> {
    let declared = (A::ACTION, subject, action_intent::<A>(subject));
    let action = ActionRun::admit(core, (branch, actor), declared, proof, approved)?;
    match run {
        ActionMode::Run(Run::Fresh) => fresh(core, (branch, actor), &action, None, write),
        ActionMode::Expected(token) => fresh(core, (branch, actor), &action, Some(token), write),
        ActionMode::Run(Run::Keyed { key, request }) => {
            let request = approved.map_or(request, |(plan, digest)| {
                plan.keyed_request(request, digest)
            });
            keyed::run(core, (branch, actor), (key, request), &action, write)
        }
    }
}

fn fresh<P, A, R, E: From<Error>>(
    core: &Arc<Core>,
    (branch, actor): (BranchId, Reader),
    action: &ActionRun,
    expected: Option<ExpectedHeadToken>,
    mut write: impl FnMut(&mut Draft<'_, P, A>) -> Result<R, E>,
) -> Result<Acted<R>, E> {
    for attempts in 1..=ATTEMPTS {
        let mut tx = core.open_tx(branch, actor, FrontDoorOp::Act)?;
        if let Some(token) = expected
            && core.rel.expected_head(branch).map_err(Error::from)? != token
        {
            return Err(Error::HeadMoved { branch }.into());
        }
        action.seal(&mut tx)?;
        let (answer, summary) = super::write_in(core, &mut tx, Some(action.decl()), &mut write)?;
        action.fence(&mut tx, actor.principal())?;
        super::note(core, &mut tx, actor.principal(), summary)?;
        match core
            .rel
            .commit(tx, expected.map(|token| (token, CommitKind::User)))
        {
            CommitOutcome::Committed(receipt) => {
                let committed = landed(core, (branch, actor), receipt, attempts)?;
                return Ok(Acted::Executed(answer, committed));
            }
            CommitOutcome::ProvenNoEffect(error) if expected.is_none() && lost_race(&error) => {}
            CommitOutcome::ProvenNoEffect(error) => return Err(Error::from(error).into()),
            CommitOutcome::Indeterminate(error) => return Ok(Acted::Indeterminate(error.into())),
        }
    }
    Err(Error::Contended { attempts: ATTEMPTS }.into())
}

/// Announces a landed write and answers what it made.
pub(super) fn landed(
    core: &Core,
    (branch, actor): (BranchId, Reader),
    receipt: Receipt,
    attempts: u8,
) -> Result<Committed, Error> {
    core.announce(
        (TransactionKind::Action, actor.principal()),
        branch,
        &receipt,
    )?;
    Ok(Committed::new(receipt, branch, attempts))
}

/// Whether a refused commit lost the branch to another commit, so the
/// write may run again on the new head.
fn lost_race(error: &worth_relational::Error) -> bool {
    matches!(
        error,
        worth_relational::Error::HeadMoved { .. }
            | worth_relational::Error::Conflict(
                ConflictReason::ReadSetChanged
                    | ConflictReason::WriteWrite
                    | ConflictReason::Rewound
            )
    )
}
