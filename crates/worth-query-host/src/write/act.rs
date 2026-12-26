//! The one write door: `session.act::<A, _>(run, subject, proof, |d| ..)`.
//! An action is admitted once (its effect posture on the branch, the
//! ability it requires on its subject, then the step-up it demands), and
//! each attempt opens a transaction on the branch head, runs the action's
//! writes, decides the required ability again through the transaction,
//! spends the admitted proof and notes the commit's account. The spine
//! rebases a commit onto a head that moved meanwhile while every row it
//! read stayed as it read it, settling it again there when only what
//! settlement read has moved; a commit that moved a row the writes read
//! runs them again on the new head. A draft with an expected head permits neither.
//! The session never holds a lock across the caller's closure.

use std::sync::Arc;

use worth_authz::FreshAuthProof;
use worth_home::{CommitOutcome, Receipt};
use worth_id::{derive, BranchId, Domain, EntityId};
use worth_query_decl::WorthAction;
use worth_relational::{ActionPlan, Reader};

use super::action::{action_intent, ActionRun};
use super::preview::{self, Staging};
use super::{keyed, Acted, Draft, Run};
use crate::diagnostics::TransactionKind;
use crate::home::{lost_race, Core, ATTEMPTS};
use crate::lifecycle::FrontDoorOp;
use crate::Error;
use worth_id::{CommitId, Stamp};
use worth_relational::DerivedReport;

/// Runs action `A` on `subject` on `branch` for `actor`, as `run` says;
/// a refusal `write` raises lands nothing and is answered as raised. With
/// `staging` the run settles once and is handed there instead of published;
/// `T` is what that answers, and a key's own answer passes through it.
pub(crate) fn act<P, A: WorthAction, R, T: From<Acted<R>>, E: From<Error>>(
    core: &Arc<Core>,
    (branch, actor): (BranchId, Reader),
    (subject, proof): (EntityId, Option<&FreshAuthProof>),
    approved: Option<(&worth_home::ApprovalProposal, ActionPlan)>,
    run: Run,
    write: impl FnMut(&mut Draft<'_, P, A>) -> Result<R, E>,
    mut staging: Option<Staging<'_, R, T, E>>,
) -> Result<T, E> {
    let intent = approved.map_or_else(|| action_intent::<A>(subject), |(plan, _)| plan.intent());
    let declared = (A::ACTION, subject, intent);
    let action = ActionRun::admit(
        core,
        (branch, actor),
        declared,
        proof,
        approved.map(|(plan, _)| plan),
        run,
    )?;
    let answer = match run {
        Run::Fresh => match staging.as_mut() {
            Some(staging) => preview::fresh(core, (branch, actor), &action, write, staging),
            None => fresh(core, (branch, actor), FreshRun::Attempt(&action, write)).map(T::from),
        },
        Run::Keyed { key, request } => {
            // A caller cannot substitute a less privileged action or subject
            // to replay a receipt. Approved plans already bind both.
            let request = match approved {
                Some((proposal, plan)) => plan.keyed_request(request, proposal.digest().to_bytes()),
                None => derive(Domain::KeyedReceipt, &[intent.as_bytes(), &request]),
            };
            let run = (key, request);
            keyed::run(core, (branch, actor), run, &action, write, staging.as_mut())
        }
    }?;
    if let Some(staging) = staging {
        staging.views.extend(action.into_view());
    }
    Ok(answer)
}

enum FreshRun<'a, P, W, F> {
    Attempt(&'a ActionRun<'a>, F),
    Preview(Option<super::StagedPreview<P, W>>),
}

fn fresh<P, A, R, E: From<Error>, F: FnMut(&mut Draft<'_, P, A>) -> Result<R, E>>(
    core: &Arc<Core>,
    (branch, actor): (BranchId, Reader),
    mut run: FreshRun<'_, P, R, F>,
) -> Result<Acted<R>, E> {
    let limit = match &run {
        FreshRun::Attempt(..) => ATTEMPTS,
        FreshRun::Preview(_) => 1,
    };
    for attempts in 1..=limit {
        let (views, deadline, attempt_result): (
            Vec<worth_relational::ReadView>,
            Option<worth_value::Timestamp>,
            Result<(R, bool, CommitOutcome), E>,
        ) = match &mut run {
            FreshRun::Preview(staged) => {
                let Some(super::StagedPreview {
                    core: origin,
                    actor: owner,
                    preview,
                    written,
                    views,
                    deadline,
                    ..
                }) = staged.take()
                else {
                    return Err(Error::ReleaseUnavailable.into());
                };
                if !Arc::ptr_eq(&origin, core) || owner != actor {
                    return Err(Error::from(worth_relational::Error::ForeignView).into());
                }
                (views, deadline, Ok((written, true, preview.publish())))
            }
            FreshRun::Attempt(action, write) => {
                let mut tx = core.open_tx(branch, actor, FrontDoorOp::Act)?;
                let view = tx.view().map_err(Error::from)?;
                let result = (|| -> Result<(R, bool, CommitOutcome), E> {
                    let answer = action.draft(core, (&mut tx, &view), &mut *write)?;
                    let fenced = tx.head_fenced();
                    Ok((answer, fenced, core.rel.commit(tx)))
                })();
                let deadline = action.deadline(&[&view])?;
                (vec![view], deadline, result)
            }
        };
        let ended = match attempt_result {
            Ok((answer, fenced, outcome)) => match outcome {
                CommitOutcome::Committed(receipt) => {
                    let committed = landed(core, (branch, actor), receipt, attempts);
                    Ok(Ended::Answered(Acted::Executed(answer, committed)))
                }
                CommitOutcome::ProvenNoEffect(error) if !fenced && lost_race(&error) => {
                    Ok(Ended::Lost)
                }
                CommitOutcome::ProvenNoEffect(error) if error.is_fatal() => {
                    Ok(Ended::HomeFailed(error))
                }
                CommitOutcome::ProvenNoEffect(error) => Err(Error::from(error).into()),
                CommitOutcome::Indeterminate(error) => {
                    Ok(Ended::Answered(Acted::indeterminate(error)))
                }
            },
            Err(refused) => Err(refused),
        };
        let answer = match ended {
            Ok(Ended::Lost) => continue,
            Ok(Ended::HomeFailed(error)) => return Err(Error::from(error).into()),
            Ok(Ended::Answered(reply)) => Ok(reply),
            Err(refused) => Err(refused),
        };
        return match &run {
            FreshRun::Attempt(action, _) => {
                withheld(action.release_after(core, views.first(), || Ok(answer)))
            }
            FreshRun::Preview(_) => {
                let refs: Vec<&worth_relational::ReadView> = views.iter().collect();
                withheld(core.release_after(
                    worth_home::ReleaseFence::Views(&refs),
                    deadline,
                    || Ok(answer),
                ))
            }
        };
    }
    Err(Error::Contended { attempts: ATTEMPTS }.into())
}

/// How one fresh attempt ended, before its release is judged.
enum Ended<R> {
    /// It lost a race: it wrote nothing and answers nothing, so it runs
    /// again.
    Lost,
    /// The home refused it as it refuses every caller, whatever any of
    /// them may see: told without a release.
    HomeFailed(worth_relational::Error),
    /// Its answer, released only once judged.
    Answered(Acted<R>),
}

/// What an action's run answered once released, or [`Acted::Withheld`]
/// when no part of it could be, a refusal alike, so whether the run landed
/// is never told. A release that cannot be judged releases nothing.
pub(super) fn withheld<R, T: From<Acted<R>>, E>(
    released: Result<Result<T, E>, Error>,
) -> Result<T, E> {
    released.unwrap_or_else(|_| Ok(Acted::Withheld.into()))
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
    /// row it read alone; more when a commit moved a row it read first. A
    /// move only settlement read is not told of: the writer may not see it.
    pub fn attempts(&self) -> u8 {
        self.attempts
    }

    /// What settling the commit's derived values did: how many outputs
    /// (required producers, derived and formula fields) it evaluated, and
    /// how many came out unchanged and stopped there. Rows settled for
    /// pairs and paths are left out, since they may rest on rows the writer
    /// cannot see: an operator reads those from [`Diagnostics`].
    ///
    /// [`Diagnostics`]: crate::Diagnostics
    pub fn derived(&self) -> DerivedReport {
        self.receipt.derived()
    }

    /// The ledger ids of the effects the commit sent.
    pub fn effects(&self) -> &[u64] {
        self.receipt.effects()
    }
}

/// Publishes `staged` directly without re-running settlement if
/// `(head, authority, policy)` has not moved since previewing.
pub(crate) fn publish_preview<P, W>(
    core: &Arc<Core>,
    actor: Reader,
    staged: super::StagedPreview<P, W>,
) -> Result<Acted<W>, Error> {
    type Unused<P, W> = fn(&mut Draft<'_, P, ()>) -> Result<W, Error>;
    let branch = staged.branch;
    fresh::<P, (), W, Error, Unused<P, W>>(core, (branch, actor), FreshRun::Preview(Some(staged)))
}
