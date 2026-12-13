//! The one write door: `session.act::<A, _>(run, subject, proof, |d| ..)`.
//! An action is admitted once (its effect posture on the branch, the
//! ability it requires on its subject, then the step-up it demands), and
//! each attempt opens a transaction on the branch head, runs the action's
//! writes, decides the required ability again through the transaction,
//! spends the admitted proof and notes the commit's account. The spine
//! rebases a commit onto a head that moved meanwhile while every row it
//! read stayed as it read it; a commit that moved one runs the writes
//! again on the new head. A draft with an expected head permits neither.
//! The session never holds a lock across the caller's closure.

use std::sync::Arc;

use worth_authz::FreshAuthProof;
use worth_id::{derive, BranchId, Domain, EntityId};
use worth_query_decl::WorthAction;
use worth_relational::{ActionPlan, CommitOutcome, ConflictReason, Reader, Receipt};

use super::action::{action_intent, ActionRun};
use super::{keyed, Acted, Draft, Run};
use crate::diagnostics::TransactionKind;
use crate::home::Core;
use crate::lifecycle::FrontDoorOp;
use crate::Error;
use worth_id::{CommitId, Stamp};
use worth_relational::DerivedReport;

/// How many times a fresh run writes before it gives up on a contended
/// head.
const ATTEMPTS: u8 = 8;

/// Runs action `A` on `subject` on `branch` for `actor`, as `run` says;
/// a refusal `write` raises lands nothing and is answered as raised.
pub(crate) fn act<P, A: WorthAction, R, E: From<Error>>(
    core: &Arc<Core>,
    (branch, actor): (BranchId, Reader),
    (subject, proof): (EntityId, Option<&FreshAuthProof>),
    approved: Option<(ActionPlan, [u8; 32])>,
    run: Run,
    write: impl FnMut(&mut Draft<'_, P, A>) -> Result<R, E>,
) -> Result<Acted<R>, E> {
    let intent = action_intent::<A>(subject);
    let declared = (A::ACTION, subject, intent);
    let action = ActionRun::admit(core, (branch, actor), declared, proof, approved, run)?;
    match run {
        Run::Fresh => fresh(core, (branch, actor), &action, write),
        Run::Keyed { key, request } => {
            // A caller cannot substitute a less privileged action or subject
            // to replay a receipt. Approved plans already bind both.
            let request = match approved {
                Some((plan, digest)) => plan.keyed_request(request, digest),
                None => derive(Domain::KeyedReceipt, &[intent.as_bytes(), &request]),
            };
            keyed::run(core, (branch, actor), (key, request), &action, write)
        }
    }
}

fn fresh<P, A, R, E: From<Error>>(
    core: &Arc<Core>,
    (branch, actor): (BranchId, Reader),
    action: &ActionRun,
    mut write: impl FnMut(&mut Draft<'_, P, A>) -> Result<R, E>,
) -> Result<Acted<R>, E> {
    for attempts in 1..=ATTEMPTS {
        let mut tx = core.open_tx(branch, actor, FrontDoorOp::Act)?;
        let view = tx.view().map_err(Error::from)?;
        action.seal(&mut tx)?;
        let (answer, log) = super::write_in(core, &mut tx, Some(action.decl()), &mut write)?;
        action.fence(&mut tx, actor.principal())?;
        super::note(core, &mut tx, actor.principal(), log.summary)?;
        let fenced = tx.head_fenced();
        let outcome = core.rel.commit(tx);
        let reply = match outcome {
            CommitOutcome::Committed(receipt) => {
                let committed = landed(core, (branch, actor), receipt, attempts);
                Acted::Executed(answer, committed)
            }
            CommitOutcome::ProvenNoEffect(error) if !fenced && lost_race(&error) => {
                continue;
            }
            CommitOutcome::ProvenNoEffect(error) => return Err(Error::from(error).into()),
            CommitOutcome::Indeterminate(error) => Acted::indeterminate(error),
        };
        return if action.releases(core, &view, reply.installed(), &log.disclosure) {
            Ok(reply)
        } else {
            Ok(Acted::Withheld)
        };
    }
    Err(Error::Contended { attempts: ATTEMPTS }.into())
}

/// Announces a landed write and answers what it made.
pub(super) fn landed(
    core: &Core,
    (branch, actor): (BranchId, Reader),
    receipt: Receipt,
    attempts: u8,
) -> Committed {
    core.announce(
        (TransactionKind::Action, actor.principal()),
        branch,
        &receipt,
    );
    Committed {
        receipt,
        branch,
        attempts,
    }
}

/// What a landed write made.
#[derive(Clone, Debug)]
pub struct Committed {
    receipt: Receipt,
    branch: BranchId,
    attempts: u8,
}

impl Committed {
    /// The commit; `None` when the write changed only home rows.
    pub fn commit(&self) -> Option<CommitId> {
        self.receipt.commit()
    }

    pub fn branch(&self) -> BranchId {
        self.branch
    }

    /// The original WAL stamp, identical to a keyed replay's. A fresh
    /// action that published nothing has [`Stamp::ZERO`].
    pub fn stamp(&self) -> Stamp {
        self.receipt.stamp()
    }

    /// The WAL position the commit was logged at.
    pub fn lsn(&self) -> u64 {
        self.receipt.lsn()
    }

    /// How many times the write ran: one when it landed on the head it
    /// began on or was rebased onto a moved head whose changes left every
    /// row it read alone; more when a commit moved a row it read first.
    pub fn attempts(&self) -> u8 {
        self.attempts
    }

    /// What settling the commit's derived values did: how many outputs
    /// (required producers, derived and formula fields) it evaluated, and
    /// how many came out unchanged and stopped there.
    pub fn derived(&self) -> DerivedReport {
        self.receipt.derived()
    }

    /// The ledger ids of the effects the commit sent.
    pub fn effects(&self) -> &[u64] {
        self.receipt.effects()
    }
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
