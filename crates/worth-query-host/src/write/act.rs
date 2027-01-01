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

use std::{cell::OnceCell, sync::Arc};

use worth_home::CommitOutcome;
use worth_id::{BranchId, EntityId};
use worth_query_decl::lowering::{ProgramScope, WorthAction};
use worth_relational::{BranchHead, ReadView, Reader};

use super::action::ActionRun;
use super::preview::{self, Staging};
use super::{keyed, Delivery, Draft, InstalledAction, PreparedAction, Request};

use crate::home::{Core, Fenced};
use crate::{Error, Shown};

use worth_relational::DEFAULT_RACE_RETRY_LIMIT;

pub(super) type Write<'a, P, A, R, E> = &'a mut dyn FnMut(&mut Draft<'_, P, A>) -> Result<R, E>;

/// Pair the derived value with the only handler allowed to consume it.
pub(crate) struct Preparation<'a, P: ProgramScope, A: InstalledAction<P>, V, E> {
    prepare: Box<dyn FnOnce(&Shown<P>) -> Result<V, E> + 'a>,
    apply: fn(&mut Draft<'_, P, A>, A, &V, &P::Resources) -> Result<A::Made, A::Refusal>,
}

impl<'a, P: ProgramScope, A: PreparedAction<P>, E> Preparation<'a, P, A, A::Prepared, E> {
    pub(crate) fn new(prepare: impl FnOnce(&Shown<P>) -> Result<A::Prepared, E> + 'a) -> Self {
        Self {
            prepare: Box::new(prepare),
            apply: A::apply_prepared,
        }
    }
}

/// A plan is admitted once. Only a miss prepares and drafts. Both ways of
/// finishing use the same request, including its review and receipt identity.
pub(crate) fn run_plan<P, A, V, T, E>(
    core: &Arc<Core>,
    resources: &P::Resources,
    target: (BranchId, Reader),
    request: Request<'_, A>,
    preparation: Option<Preparation<'_, P, A, V, E>>,
    mut check: impl FnMut(&A::Made) -> Result<(), E>,
    staging: Option<Staging<'_, A::Made, T, E>>,
) -> Result<T, E>
where
    P: ProgramScope,
    A: InstalledAction<P>,
    T: From<(A::Made, Option<Delivery>)>,
    E: From<Error> + From<A::Refusal>,
{
    let decl = A::ACTION;
    if preparation.is_none() {
        request.require_ordinary::<P>()?;
    } else if decl.approval_rule().is_some() || decl.fresh_auth_policy().is_some() {
        return Err(Error::unsupported(
            decl.name(),
            "quorum and fresh_auth cannot authorize prepared values",
        )
        .into());
    }
    let action = ActionRun::admit(
        core,
        target,
        (decl, request.subject, request.plan.intent()),
        request.proof,
        request.approved.map(|(plan, _)| plan),
        request.repeat,
    )?;
    action.perform(staging, |action, staging| {
        let (branch, reader) = target;
        let prepared = OnceCell::new();
        let work = preparation.map(
            |Preparation { prepare, apply }| -> keyed::Preparation<'_, E> {
                let (request, prepared) = (&request, &prepared);
                Box::new(move |head: BranchHead, view: ReadView| {
                    action.check_preparation(&view)?;
                    request.check_preparation_head(head)?;
                    let posture = view.posture().map_err(Error::from)?.into();
                    let shown =
                        Shown::from_view(core, reader, head, Fenced { posture, view }, core.now()?);
                    let value = prepare(&shown)?;
                    prepared
                        .set((*shown.head(), value, apply))
                        .map_err(|_| Error::release_unavailable())?;
                    Ok(())
                })
            },
        );
        let needs_value = work.is_some();
        let mut write = |draft: &mut Draft<'_, P, A>| {
            let value = prepared.get();
            let fence = value.map(|(head, _, _)| (action, head));
            request.apply(draft, fence, |draft, input| {
                let made = match value {
                    Some((_, value, apply)) => apply(draft, input, value, resources)?,
                    None if needs_value => return Err(Error::release_unavailable().into()),
                    None => A::apply(draft, input, resources)?,
                };
                check(&made)?;
                Ok(made)
            })
        };
        if let Some(retry) = request.repeat {
            keyed::run(
                core,
                resources,
                target,
                (retry.key, retry.request, request.reviewed),
                action,
                &mut write,
                work,
                staging,
            )
        } else {
            if let Some(work) = work {
                let view = core.open_view(branch, reader, None)?.view;
                let (head, _) = view.branch_head().map_err(Error::from)?;
                work(head, view)?;
            }
            unkeyed(core, resources, target, action, &mut write, staging)
        }
    })
}

impl ActionRun<'_> {
    /// Publication must recheck the admission view as well as the draft view.
    fn perform<R, T, E>(
        self,
        mut staging: Option<Staging<'_, R, T, E>>,
        run: impl FnOnce(&Self, Option<&mut Staging<'_, R, T, E>>) -> Result<T, E>,
    ) -> Result<T, E> {
        let answer = run(&self, staging.as_mut())?;
        if let Some(staging) = staging {
            staging.views.extend(self.into_view());
        }
        Ok(answer)
    }
}

/// Non-plan writes (batches, ephemeral and platform actions) have no receipt.
pub(crate) fn act<
    P: ProgramScope,
    A: WorthAction,
    R,
    T: From<(R, Option<Delivery>)>,
    E: From<Error>,
>(
    core: &Arc<Core>,
    resources: &P::Resources,
    target: (BranchId, Reader),
    subject: EntityId,
    intent: worth_authz::IntentDigest,
    write: Write<'_, P, A, R, E>,
    staging: Option<Staging<'_, R, T, E>>,
) -> Result<T, E> {
    let action = ActionRun::admit(core, target, (A::ACTION, subject, intent), None, None, None)?;
    action.perform(staging, |action, staging| {
        unkeyed(core, resources, target, action, write, staging)
    })
}

fn unkeyed<P: ProgramScope, A, R, T: From<(R, Option<Delivery>)>, E: From<Error>>(
    core: &Arc<Core>,
    resources: &P::Resources,
    target: (BranchId, Reader),
    action: &ActionRun<'_>,
    write: Write<'_, P, A, R, E>,
    staging: Option<&mut Staging<'_, R, T, E>>,
) -> Result<T, E> {
    if let Some(staging) = staging {
        return preview::fresh(core, resources, target, action, write, staging);
    }
    let (branch, actor) = target;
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
        return withheld(action.release_after(core, Some(&view), || Ok(answer))).map(T::from);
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
