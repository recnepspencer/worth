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
use worth_id::{BranchId, EntityId};
use worth_query_decl::lowering::{ProgramScope, WorthAction};
use worth_relational::{ActionPlan, Reader};

use super::action::ActionRun;
use super::preview::{self, Staging};
use super::{keyed, Draft, Repeat};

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
    T: From<(R, Option<Receipt>)>,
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
    run: Repeat,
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
        Repeat::Fresh => match staging.as_mut() {
            Some(staging) => {
                preview::fresh(core, resources, (branch, actor), &action, write, staging)
            }
            None => fresh(
                core,
                (branch, actor),
                FreshRun::Attempt(&action, resources, write),
            )
            .map(T::from),
        },
        Repeat::Keyed { key, request } => {
            let run = (key, request, reviewed);
            keyed::run(
                core,
                resources,
                (branch, actor),
                run,
                &action,
                codec.ok_or_else(Error::release_unavailable)?,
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

enum FreshRun<'a, P: ProgramScope, A, W, E> {
    Attempt(&'a ActionRun<'a>, &'a P::Resources, Write<'a, P, A, W, E>),
    Preview(Option<super::StagedPreview<P, W>>),
}

fn fresh<P: ProgramScope, A, R, E: From<Error>>(
    core: &Arc<Core>,
    (branch, actor): (BranchId, Reader),
    mut run: FreshRun<'_, P, A, R, E>,
) -> Result<(R, Option<Receipt>), E> {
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
            FreshRun::Attempt(action, resources, write) => {
                let mut tx = core.open_tx(branch, actor)?;
                let view = tx.view().map_err(Error::from)?;
                let result = (|| -> Result<(R, bool, CommitOutcome), E> {
                    let answer = action.draft(core, (&mut tx, &view), *resources, &mut **write)?;
                    let named = tx.names_head();
                    Ok((answer, named, core.rel.commit(tx)))
                })();
                let deadline = action.deadline(&[&view])?;
                (vec![view], deadline, result)
            }
        };
        let answer = match attempt_result {
            Ok((answer, _, CommitOutcome::Committed(receipt))) => {
                Ok((answer, Some(receipt.with_attempts(attempts))))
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
            Ok((_, _, CommitOutcome::Indeterminate(error))) => {
                Err(Error::from(worth_relational::Error::OutcomeUnknown(Box::new(error))).into())
            }
            Err(refused) => Err(refused),
        };
        return match &run {
            FreshRun::Attempt(action, ..) => {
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
            encode: |made| Ok(made.canonical_encode()?),
            decode: |bytes| Ok(R::canonical_decode(bytes)?),
        }
    }
}

/// Publishes `staged` directly without re-running settlement if
/// `(head, authority, policy)` has not moved since previewing.
pub(crate) fn publish_preview<P: ProgramScope, W>(
    core: &Arc<Core>,
    actor: Reader,
    staged: super::StagedPreview<P, W>,
) -> Result<(W, Option<Receipt>), Error> {
    let branch = staged.branch;
    fresh::<P, (), W, Error>(core, (branch, actor), FreshRun::Preview(Some(staged)))
}
