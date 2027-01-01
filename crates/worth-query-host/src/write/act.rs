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
use worth_query_decl::lowering::{ProgramScope, WorthAction};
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
pub(crate) fn act<P: ProgramScope, A: WorthAction, R, T: From<Acted<R>>, E: From<Error>>(
    core: &Arc<Core>,
    resources: &P::Resources,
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
            Some(staging) => {
                preview::fresh(core, resources, (branch, actor), &action, write, staging)
            }
            None => attempt(core, (branch, actor), &action, resources, write).map(T::from),
        },
        Repeat::Keyed { key, request } => {
            // A caller cannot substitute a less privileged action or subject
            // to replay a receipt. Approved plans already bind both.
            let request = match approved {
                Some((proposal, plan)) => plan.keyed_request(request, proposal.digest().to_bytes()),
                None => derive(Domain::KeyedReceipt, &[intent.as_bytes(), &request]),
            };
            let run = (key, request, reviewed);
            keyed::run(
                core,
                resources,
                (branch, actor),
                run,
                &action,
                write,
                staging.as_mut(),
            )
        }
    }?;
    if let Some(staging) = staging {
        staging.views.extend(action.into_view());
    }
    Ok(answer)
}

fn attempt<P: ProgramScope, A, R, E: From<Error>>(
    core: &Arc<Core>,
    (branch, actor): (BranchId, Reader),
    action: &ActionRun<'_>,
    resources: &P::Resources,
    write: Write<'_, P, A, R, E>,
) -> Result<Acted<R>, E> {
    for attempts in 1..=DEFAULT_RACE_RETRY_LIMIT {
        let mut tx = core.open_tx(branch, actor)?;
        let view = tx.view().map_err(Error::from)?;
        let attempt_result = (|| -> Result<(R, bool, CommitOutcome), E> {
            let answer = action.draft(core, (&mut tx, &view), resources, &mut *write)?;
            let named = tx.names_head();
            Ok((answer, named, core.rel.commit(tx)))
        })();
        let answer = match attempt_result {
            Ok((_, false, CommitOutcome::ProvenNoEffect(ref error))) if error.is_lost_race() => {
                continue
            }
            Ok((written, _, outcome)) => {
                fresh(branch, attempts, written, outcome)?.map_err(E::from)
            }
            Err(refused) => Err(refused),
        };
        return withheld(action.release_after(core, Some(&view), || Ok(answer)));
    }
    Err(
        worth_query_runtime::error_from_inner(worth_query_runtime::ErrorInner::Contended {
            attempts: DEFAULT_RACE_RETRY_LIMIT,
        })
        .into(),
    )
}

/// Both immediate and inspected writes release a definitive result through
/// the reader fence. Fatal failures bypass disclosure masking.
pub(super) fn fresh<W>(
    branch: BranchId,
    attempts: u8,
    written: W,
    outcome: CommitOutcome,
) -> Result<Result<Acted<W>, Error>, Error> {
    Ok(match outcome {
        CommitOutcome::Committed(receipt) => {
            Ok(Acted::Executed(written, landed(branch, receipt, attempts)))
        }
        CommitOutcome::Indeterminate(error) => Ok(Acted::indeterminate(error)),
        CommitOutcome::ProvenNoEffect(error) if error.is_fatal() => return Err(error.into()),
        CommitOutcome::ProvenNoEffect(error) => Err(error.into()),
    })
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

    pub(crate) fn lsn_inner(&self) -> u64 {
        self.receipt.lsn()
    }

    pub(crate) fn attempts_inner(&self) -> u8 {
        self.attempts
    }

    pub(crate) fn derived_inner(&self) -> DerivedReport {
        self.receipt.derived()
    }

    /// The ledger ids of the effects the commit sent.
    pub fn effects(&self) -> &[u64] {
        self.receipt.effects()
    }
}
