//! Declared actions: an action with an external effect is refused on a speculative branch, the
//! ability it requires on its subject is decided before it runs or replays and again in its own
//! commit, a step-up it demands is admitted before it runs and spent in its own commit, and the
//! action writes only the rows and fields it declares.

use super::{Draft, Repeat};
use crate::{home::Core, Error};
use std::sync::Arc;
use worth_authz::{
    Ability, FreshAuthAdmission, FreshAuthDecision, FreshAuthProof, GrantTarget, IntentDigest,
    Rights,
};
use worth_home::ReleaseFence;
use worth_id::{derive, BranchId, Domain, EntityId};
use worth_query_decl::lowering::{ActionDecl, WorthAction};
use worth_relational::{ReadView, Reader, StepUp, Tx};
use worth_value::Timestamp;

/// The action and its declared subject. For actions requiring fresh authentication,
/// the intent also binds the action version and exact canonical input.
pub fn action_intent<A: WorthAction + worth_query_decl::lowering::WorthRow>(
    actor: EntityId,
    input: A,
) -> Result<IntentDigest, Error> {
    let subject = input.subject(actor).into();
    input_intent::<A>(subject, &input.into_slots()?)
}

pub(crate) fn input_intent<A: WorthAction>(
    subject: EntityId,
    slots: &Vec<Option<worth_value::Value>>,
) -> Result<IntentDigest, Error> {
    let name = A::ACTION.name().as_bytes();
    let subject = subject.to_le_bytes();
    // A step-up proof must stand alone for the version and exact input.
    // Ordinary keyed requests already bind their slots in Run::resolve.
    // Framing an empty proof payload there would change archived receipts.
    let digest = if A::ACTION.fresh_auth_policy().is_some() {
        let payload = worth_value::encode_column(slots)?;
        derive(
            Domain::Action,
            &[
                name,
                &A::ACTION.version().to_le_bytes(),
                &subject,
                payload.as_bytes(),
            ],
        )
    } else {
        derive(Domain::Action, &[name, &subject])
    };
    Ok(IntentDigest::new(digest))
}

/// An admitted action about to run.
pub(crate) struct ActionRun<'a> {
    proof: Option<&'a FreshAuthProof>,
    decl: ActionDecl,
    subject: EntityId,
    intent: IntentDigest,
    view: Option<ReadView>,
    pub(crate) admission: Option<FreshAuthAdmission>,
    approved: Option<&'a worth_home::ApprovalProposal>,
}

impl<'a> ActionRun<'a> {
    /// Admits `decl` on `branch` for `actor`: its effect posture, the ability it requires on
    /// `subject`, then its step-up with `proof` for `intent` on `subject`. A keyed run is
    /// admitted before its receipt replays, so a revoked ability replays nothing.
    pub(crate) fn admit(
        core: &Arc<Core>,
        (branch, actor): (BranchId, Reader),
        (decl, subject, intent): (ActionDecl, EntityId, IntentDigest),
        proof: Option<&'a FreshAuthProof>,
        approved: Option<&'a worth_home::ApprovalProposal>,
        mode: Repeat,
    ) -> Result<Self, Error> {
        core.require_open()?;
        if let Some(rule) = decl.approval_rule()
            && approved.is_none()
        {
            return Err(worth_authz::Error::QuorumUnmet {
                branch,
                rule: rule.id(),
            }
            .into());
        }
        if sends_effects(&decl) && core.speculative(branch)? {
            return Err(worth_query_runtime::error_from_inner(
                worth_query_runtime::ErrorInner::SpeculativeEffect {
                    action: decl.name(),
                },
            ));
        }
        // An ordinary fresh action takes its release evidence from its
        // transaction. Committing alone does not require branch entry.
        let run = Self {
            decl,
            subject,
            intent,
            approved,
            proof,
            admission: None,
            view: None,
        };
        if mode == Repeat::Fresh
            && decl.required_ability().is_none()
            && decl.fresh_auth_policy().is_none()
        {
            return Ok(run);
        }
        let view = core.open_view(branch, actor, None)?.view;
        if mode != Repeat::Fresh {
            view.require_on_branch(Ability::Commit)?;
        }
        if let Some(ability) = decl.required_ability() {
            let permitted = view.permits_acting(ability, GrantTarget::Entity(subject))?;
            Self::decide(&decl, subject, permitted, actor.principal())?;
        }
        let admission = match decl.fresh_auth_policy() {
            None => None,
            Some(_) => {
                let needed = Rights::NONE.with(decl.required_ability().unwrap_or(Ability::Write));
                let admission = match core.config.action_policy(decl.name()) {
                    Some(policy) => match view.step_up(
                        subject,
                        StepUp {
                            policy,
                            intent,
                            needed,
                        },
                        proof,
                    )? {
                        FreshAuthDecision::Allowed(admission) => Some(admission),
                        FreshAuthDecision::Denied(_) => None,
                    },
                    None => None,
                };
                if admission.is_none() {
                    if let Some(plan) = approved
                        && let Some(case) = core.rel.reviewed_case(plan)?
                    {
                        core.release_after(ReleaseFence::Views(&[&view]), None, || {
                            let answered = match mode {
                                Repeat::Fresh => false,
                                Repeat::Keyed { key, request } => core.rel.answered_action(
                                    branch,
                                    actor,
                                    key.raw(),
                                    case.action()
                                        .keyed_request(request, plan.digest().to_bytes()),
                                    key.issued(),
                                    run.required(),
                                )?,
                            };
                            case.check_challenge(answered, || core.refresh_case(&view, case, None))
                        })?;
                    }
                    return Err(worth_query_runtime::error_from_inner(
                        worth_query_runtime::ErrorInner::StepUpRequired(subject),
                    ));
                }
                admission
            }
        };
        Ok(Self {
            view: Some(view),
            admission,
            ..run
        })
    }
    pub(super) fn required(&self) -> Option<(Ability, EntityId)> {
        self.decl
            .required_ability()
            .map(|ability| (ability, self.subject))
    }
    /// What `compute` answers, a refusal included, handed over only once every disclosure behind
    /// it may still be released ([`Core::release_after`]) to the admitted step-up's deadline:
    /// the admission's, and every disclosure the final `attempt` made, queries included. A
    /// replay relies on admission alone.
    pub(super) fn release_after<T, E: From<Error>>(
        &self,
        core: &Core,
        attempt: Option<&ReadView>,
        compute: impl FnOnce() -> Result<T, E>,
    ) -> Result<T, E> {
        let views: Vec<&ReadView> = self.view.iter().chain(attempt).collect();
        match (views.is_empty(), self.deadline(&views)) {
            (false, Ok(deadline)) => {
                core.release_after(ReleaseFence::Views(&views), deadline, compute)
            }
            // Nothing to judge by releases nothing, whatever was answered.
            (true, _) => match compute() {
                Ok(_) | Err(_) => Err(Error::release_unavailable().into()),
            },
            (false, Err(refused)) => match compute() {
                Ok(_) | Err(_) => Err(refused.into()),
            },
        }
    }
    /// Until when the admitted step-up lets what `views` disclosed be
    /// released; `None` with no step-up, or no time limit.
    pub(super) fn deadline(&self, views: &[&ReadView]) -> Result<Option<Timestamp>, Error> {
        match (self.admission, views.first()) {
            (Some(admission), Some(view)) => Ok(admission
                .deadline(view.audience().principal(), self.intent)
                .map_err(worth_authz::Error::from)?),
            (None, _) | (Some(_), None) => Ok(None),
        }
    }
    pub(super) fn into_view(self) -> Option<ReadView> {
        self.view
    }
    /// Drafts the admitted action in `tx`, one attempt: `write` runs judged through `view`, the
    /// transaction's own, and the commit it drafts is fenced and noted.
    pub(super) fn draft<P: worth_query_decl::lowering::ProgramScope, A, R, E: From<Error>>(
        &self,
        core: &Arc<Core>,
        (tx, view): (&mut Tx, &ReadView),
        resources: &P::Resources,
        write: impl FnOnce(&mut Draft<'_, P, A>) -> Result<R, E>,
    ) -> Result<R, E> {
        let principal = view.audience().principal();
        self.seal(core, tx, view)?;
        tx.bind_action_subject(self.subject).map_err(Error::from)?;
        let (answer, log) =
            super::write_in(core, (&mut *tx, view), Some(&self.decl), resources, write)?;
        self.fence(tx, principal)?;
        super::note(core, tx, principal, log.summary).map_err(Error::from)?;
        Ok(answer)
    }
    /// Seal approvals against the committed subject before any caller writes.
    pub(super) fn seal(&self, core: &Arc<Core>, tx: &mut Tx, view: &ReadView) -> Result<(), Error> {
        if let Some(proposal) = self.approved {
            let refreshed;
            let proposal = if let Some(case) = core.rel.reviewed_case(proposal)? {
                let current = core.refresh_case(view, case, Some(tx))?;
                refreshed = proposal.clone().with_case(current);
                &refreshed
            } else {
                proposal
            };
            let work = core.review_work();
            core.rel
                .spend_approval(tx, proposal, self.proof, self.admission, &work)
                .map_err(|e| {
                    if matches!(
                        e,
                        worth_relational::Error::Authz(worth_authz::Error::FreshAuthRefused { .. })
                    ) {
                        worth_query_runtime::error_from_inner(
                            worth_query_runtime::ErrorInner::StepUpRequired(self.subject),
                        )
                    } else {
                        e.into()
                    }
                })?;
        }
        Ok(())
    }
    /// Fences the admitted action into `tx`: decides its required ability on its subject again
    /// through the transaction's tracked facts, and requires it of the commit's seal, so a
    /// revocation landing since admission, or a grant lapsing before the seal, refuses the
    /// commit; and spends the admitted proof, so it is spent exactly when the action commits; a
    /// proof spent meanwhile refuses as missing.
    pub(crate) fn fence(&self, tx: &mut Tx, principal: EntityId) -> Result<(), Error> {
        if let Some(ability) = self.decl.required_ability() {
            let permitted = tx.permits(ability, self.subject)?;
            Self::decide(&self.decl, self.subject, permitted, principal)?;
            tx.require(ability, self.subject);
        }
        if self.approved.is_some() {
            return Ok(());
        }
        let Some(admission) = self.admission else {
            return Ok(());
        };
        match tx.spend_fresh_auth(principal, self.intent, admission) {
            Ok(_) => Ok(()),
            Err(worth_relational::Error::Authz(worth_authz::Error::FreshAuthRefused {
                ..
            })) => Err(worth_query_runtime::error_from_inner(
                worth_query_runtime::ErrorInner::StepUpRequired(self.subject),
            )),
            Err(other) => Err(other.into()),
        }
    }
    /// Refuses `principal` the required ability on the subject unless it
    /// was `permitted`; an unseen subject refuses alike.
    fn decide(
        decl: &ActionDecl,
        subject: EntityId,
        permitted: bool,
        principal: EntityId,
    ) -> Result<(), Error> {
        match (permitted, decl.required_ability()) {
            (false, Some(ability)) => Err(worth_authz::Error::MissingRight {
                principal,
                ability,
                target: GrantTarget::Entity(subject),
            }
            .into()),
            (true, _) | (_, None) => Ok(()),
        }
    }
}

/// Whether action `decl` may send external effects.
pub(crate) fn sends_effects(decl: &ActionDecl) -> bool {
    decl.is_external()
}
