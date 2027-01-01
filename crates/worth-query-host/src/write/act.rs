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
use worth_home::CommitOutcome;
use worth_id::{BranchId, EntityId};
use worth_query_decl::lowering::{ProgramScope, WorthAction};
use worth_relational::{ActionPlan, Reader};

use super::action::ActionRun;
use super::preview::{self, Staging};
use super::{keyed, Delivery, Draft, Repeat};

use crate::home::Core;
use crate::Error;

use worth_relational::DEFAULT_RACE_RETRY_LIMIT;

pub(super) type Write<'a, P, A, R, E> = &'a mut dyn FnMut(&mut Draft<'_, P, A>) -> Result<R, E>;

/// Runs action `A` on `subject` on `branch` for `actor`, as `run` says;
/// a refusal `write` raises lands nothing and is answered as raised. With
/// `staging` the run settles once and is handed there instead of published;
/// `T` is what that answers, and a key's own answer passes through it.
pub(crate) fn act<
    P: ProgramScope,
    A: WorthAction,
    R,
    T: From<(R, Option<Delivery>)>,
    E: From<Error>,
>(
    core: &Arc<Core>,
    resources: &P::Resources,
    (branch, actor): (BranchId, Reader),
    (subject, proof, reviewed): (
        EntityId,
        Option<&FreshAuthProof>,
        Option<&crate::ReviewedHead>,
    ),
    approved: Option<(&worth_home::ApprovalProposal, ActionPlan)>,
    intent: worth_authz::IntentDigest,
    run: Option<Repeat>,
    codec: Option<Codec<R>>,
    write: Write<'_, P, A, R, E>,
    mut staging: Option<Staging<'_, R, T, E>>,
) -> Result<T, E> {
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
        None => match staging.as_mut() {
            Some(staging) => {
                preview::fresh(core, resources, (branch, actor), &action, write, staging)
            }
            None => attempt(core, (branch, actor), &action, resources, write).map(T::from),
        },
        Some(Repeat { key, request, .. }) => {
            let run = (key, request, reviewed);
            keyed::run(
                core,
                resources,
                (branch, actor),
                run,
                &action,
                codec.ok_or_else(Error::release_unavailable)?,
                write,
                None,
                staging.as_mut(),
            )
        }
    }?;
    if let Some(staging) = staging {
        staging.views.extend(action.into_view());
    }
    Ok(answer)
}

pub(crate) fn attempt<P: ProgramScope, A, R, E: From<Error>>(
    core: &Arc<Core>,
    (branch, actor): (BranchId, Reader),
    action: &ActionRun<'_>,
    resources: &P::Resources,
    write: Write<'_, P, A, R, E>,
) -> Result<(R, Option<Delivery>), E> {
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
            Ok((written, _, outcome)) => fresh(attempts, written, outcome)?.map_err(E::from),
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
/// the reader fence. Only fatal failures and a payload-free WAL disposition can leave without disclosure.
pub(super) fn fresh<W>(
    attempts: u8,
    written: W,
    outcome: CommitOutcome,
) -> Result<Result<(W, Option<Delivery>), Error>, Error> {
    Ok(match outcome {
        CommitOutcome::Committed(receipt) => Ok((
            written,
            Some(Delivery::Published(receipt.with_attempts(attempts))),
        )),
        CommitOutcome::Indeterminate(_) => {
            return Err(worth_query_runtime::error_from_inner(
                worth_query_runtime::ErrorInner::Indeterminate,
            ))
        }
        CommitOutcome::ProvenNoEffect(error) if error.is_fatal() => return Err(error.into()),
        CommitOutcome::ProvenNoEffect(error) => Err(error.into()),
    })
}

pub(super) fn withheld<T, E: From<Error>>(released: Result<Result<T, E>, Error>) -> Result<T, E> {
    released.map_err(|_| E::from(Error::release_unavailable()))?
}

/// Available only at a receipt-bearing entry point.
pub(crate) struct Codec<R> {
    pub(super) encode: fn(&R) -> Result<Vec<u8>, Error>,
    pub(super) decode: fn(&[u8]) -> Result<R, Error>,
}
impl<R: worth_query_decl::Made> Codec<R> {
    pub(crate) fn identity() -> Self {
        Self {
            encode: |made| Ok(worth_value::encode_column(made)?.into_vec()),
            decode: |bytes| {
                Ok(worth_value::decode_admitted(
                    bytes,
                    worth_value::DecodeBudget::STORED,
                )?)
            },
        }
    }
}
