//! Shared admission and publication for latest and reviewed actions.
//! An action is admitted once (its effect posture on the branch, the
//! ability it requires on its subject, then the step-up it demands), and
//! each attempt opens a transaction on the branch head, runs the action's
//! writes, decides the required ability again through the transaction,
//! spends the admitted proof and notes the commit's account. The spine
//! rebases a commit onto a head that moved meanwhile while every row it
//! read stayed as it read it, settling it again there when only what
//! settlement read has moved; a commit that moved a row the writes read
//! runs them again on the new head. A reviewed action permits neither.
//! The session never holds a lock across the caller's closure.

use std::sync::Arc;

use worth_authz::FreshAuthProof;
use worth_home::{CommitOutcome, Receipt};
use worth_id::{derive, BranchId, Domain, EntityId};
use worth_query_decl::WorthAction;
use worth_relational::{ActionPlan, Reader};

use super::action::{action_intent, ActionRun};
use super::preview::{self, Staging};
use super::{keyed, Acted, Draft, Repeat};

use crate::home::Core;
use crate::Error;
use worth_id::{CommitId, Stamp};
use worth_relational::DerivedReport;
use worth_relational::DEFAULT_RACE_RETRY_LIMIT;

pub(super) type Write<'a, P, A, R, E> = &'a mut dyn FnMut(&mut Draft<'_, P, A>) -> Result<R, E>;

/// Runs action `A` on `subject` on `branch` for `actor`, as `run` says;
/// a refusal `write` raises lands nothing and is answered as raised. With
/// `staging` the run settles once and is handed there instead of published;
/// `T` is what that answers, and a key's own answer passes through it.
pub(crate) fn act<P, A: WorthAction, R, T: From<Acted<R>>, E: From<Error>>(
    core: &Arc<Core>,
    (branch, actor): (BranchId, Reader),
    (subject, proof, reviewed): (
        EntityId,
        Option<&FreshAuthProof>,
        Option<&crate::ReviewedHead>,
    ),
    approved: Option<(&worth_home::ApprovalProposal, ActionPlan)>,
    run: Repeat,
    write: Write<'_, P, A, R, E>,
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
        Repeat::Fresh => match staging.as_mut() {
            Some(staging) => preview::fresh(core, (branch, actor), &action, write, staging),
            None => fresh(core, (branch, actor), FreshRun::Attempt(&action, write)).map(T::from),
        },
        Repeat::Keyed { key, request } => {
            // A caller cannot substitute a less privileged action or subject
            // to replay a receipt. Approved plans already bind both.
            let request = match approved {
                Some((proposal, plan)) => plan.keyed_request(request, proposal.digest().to_bytes()),
                None => derive(Domain::KeyedReceipt, &[intent.as_bytes(), &request]),
            };
            let run = (key, request, reviewed);
            keyed::run(core, (branch, actor), run, &action, write, staging.as_mut())
        }
    }?;
    if let Some(staging) = staging {
        staging.views.extend(action.into_view());
    }
    Ok(answer)
}

enum FreshRun<'a, P, A, W, E> {
    Attempt(&'a ActionRun<'a>, Write<'a, P, A, W, E>),
    Preview(Option<super::StagedPreview<P, W>>),
}

fn fresh<P, A, R, E: From<Error>>(
    core: &Arc<Core>,
    (branch, actor): (BranchId, Reader),
    mut run: FreshRun<'_, P, A, R, E>,
) -> Result<Acted<R>, E> {
    let limit = match &run {
        FreshRun::Attempt(..) => DEFAULT_RACE_RETRY_LIMIT,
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
                    return Err(Error::release_unavailable().into());
                };
                if !Arc::ptr_eq(&origin, core) || owner != actor {
                    return Err(Error::from(worth_relational::Error::ForeignView).into());
                }
                (views, deadline, Ok((written, true, preview.publish())))
            }
            FreshRun::Attempt(action, write) => {
                let mut tx = core.open_tx(branch, actor)?;
                let view = tx.view().map_err(Error::from)?;
                let result = (|| -> Result<(R, bool, CommitOutcome), E> {
                    let answer = action.draft(core, (&mut tx, &view), &mut **write)?;
                    let named = tx.names_head();
                    Ok((answer, named, core.rel.commit(tx)))
                })();
                let deadline = action.deadline(&[&view])?;
                (vec![view], deadline, result)
            }
        };
        let answer = match attempt_result {
            Ok((answer, _, CommitOutcome::Committed(receipt))) => {
                Ok(Acted::Executed(answer, landed(branch, receipt, attempts)))
            }
            Ok((_, named, CommitOutcome::ProvenNoEffect(error))) => {
                if !named && error.is_lost_race() {
                    continue;
                }
                if error.is_fatal() {
                    return Err(Error::from(error).into());
                }
                Err(Error::from(error).into())
            }
            Ok((_, _, CommitOutcome::Indeterminate(error))) => Ok(Acted::indeterminate(error)),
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
    Err(
        worth_query_runtime::error_from_inner(worth_query_runtime::ErrorInner::Contended {
            attempts: DEFAULT_RACE_RETRY_LIMIT,
        })
        .into(),
    )
}

/// What an action's run answered once released, or [`Acted::Withheld`]
/// when no part of it could be, a refusal alike, so whether the run landed
/// is never told. A release that cannot be judged releases nothing.
pub(super) fn withheld<R, T: From<Acted<R>>, E>(
    released: Result<Result<T, E>, Error>,
) -> Result<T, E> {
    released.unwrap_or_else(|_| Ok(Acted::Withheld.into()))
}

pub(super) fn landed(branch: BranchId, receipt: Receipt, attempts: u8) -> Committed {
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
    /// The head at this write's own publication, if it named a branch.
    pub fn head(&self) -> Option<worth_relational::BranchHead> {
        self.receipt.head()
    }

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
    let branch = staged.branch;
    fresh::<P, (), W, Error>(core, (branch, actor), FreshRun::Preview(Some(staged)))
}
