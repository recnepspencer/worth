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
use worth_id::{BranchId, EntityId};
use worth_query_decl::lowering::ActionDecl;
use worth_relational::{ReadView, Reader, StepUp, Tx};
use worth_value::Timestamp;

/// A signed candidate is drafted before voting. Its ability must be
/// checked before calling the handler, but no approval can be spent yet.
#[derive(Clone, Copy)]
pub(crate) enum DraftAuthority<'a> {
    Admitted(&'a ActionRun<'a>),
    SignedCandidate(ActionDecl, EntityId),
}

/// An admitted action about to run.
pub(crate) struct ActionRun<'a> {
    proof: Option<&'a FreshAuthProof>,
    decl: ActionDecl,
    subject: EntityId,
    view: Option<ReadView>,
    admission: Option<(FreshAuthAdmission, IntentDigest)>,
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
        keyed: Option<Repeat>,
        needs_entry: bool,
    ) -> Result<Self, Error> {
        core.require_open()?;
        if let Some(rule) = decl.approval_rule()
            && approved.is_none()
            && keyed.is_none()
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
            approved,
            proof,
            admission: None,
            view: None,
        };
        if keyed.is_none()
            && !needs_entry
            && decl.required_ability().is_none()
            && decl.fresh_auth_policy().is_none()
        {
            return Ok(run);
        }
        let view = core.open_view(branch, actor, None)?.view;
        if keyed.is_some() {
            view.require_on_branch(Ability::Commit)?;
        }
        run.check_required(&view)?;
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
                        FreshAuthDecision::Allowed(admission) => Some((admission, intent)),
                        FreshAuthDecision::Denied(_) => None,
                    },
                    None => None,
                };
                if admission.is_none() {
                    if let Some(plan) = approved
                        && let Some(case) = core.rel.reviewed_case(plan)?
                    {
                        core.release_after(ReleaseFence::Views(&[&view]), None, || {
                            let answered = match keyed {
                                None => false,
                                Some(Repeat { key, request, .. }) => core.rel.answered_action(
                                    branch,
                                    actor,
                                    key.raw(),
                                    request,
                                    key.issued(),
                                    run.required(),
                                )?,
                            };
                            case.check_challenge(answered, || core.refresh_case(&view, case, None))
                        })?;
                    }
                    return Err(worth_query_runtime::error_from_inner(
                        worth_query_runtime::ErrorInner::StepUpRequired(subject, Some(intent)),
                    ));
                }
                admission
            }
        };
        // Compare only admitted evidence. A declined step-up has already
        // taken the normal challenge path, before any keyed lookup.
        let commit = keyed.map_or(*intent.as_bytes(), |retry| retry.intent);
        let authenticated = admission.and(proof).map(|p| *p.intent().as_bytes());
        if !worth_query_runtime::plan_agrees(
            *intent.as_bytes(),
            authenticated,
            approved.map(|proposal| *proposal.intent().as_bytes()),
            commit,
        ) {
            return Err(worth_relational::Error::StalePlan(
                worth_relational::StalePlanReason::EvidenceChanged,
            )
            .into());
        }
        Ok(Self {
            view: Some(view),
            admission,
            ..run
        })
    }
    pub(crate) fn check_preparation(&self, view: &ReadView) -> Result<(), Error> {
        view.require_on_branch(Ability::Enter)?;
        view.require_on_branch(Ability::Commit)?;
        self.check_required(view)
    }

    fn check_required(&self, view: &ReadView) -> Result<(), Error> {
        if let Some((ability, subject)) = self.required() {
            let permitted = view.permits_acting(ability, GrantTarget::Entity(subject))?;
            Self::decide(&self.decl, subject, permitted, view.audience().principal())?;
        }
        Ok(())
    }

    pub(crate) fn admission(&self) -> Option<FreshAuthAdmission> {
        self.admission.map(|(admission, _)| admission)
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
            (Some((admission, intent)), Some(view)) => Ok(admission
                .deadline(view.audience().principal(), intent)
                .map_err(worth_authz::Error::from)?),
            (None, _) | (Some(_), None) => Ok(None),
        }
    }
    pub(super) fn has_view(&self) -> bool {
        self.view.is_some()
    }
    pub(super) fn into_view(self) -> Option<ReadView> {
        self.view
    }
    /// Bind, confine and account for a single draft on the supplied view.
    pub(crate) fn draft<P: worth_query_decl::lowering::ProgramScope, A, R, E: From<Error>>(
        authority: DraftAuthority<'_>,
        core: &Arc<Core>,
        (tx, view): (&mut Tx, &ReadView),
        resources: &P::Resources,
        write: impl FnOnce(&mut Draft<'_, P, A>) -> Result<R, E>,
    ) -> Result<R, E> {
        let principal = view.audience().principal();
        let (decl, subject) = match authority {
            DraftAuthority::Admitted(run) => {
                run.seal(core, tx, view)?;
                (run.decl, run.subject)
            }
            DraftAuthority::SignedCandidate(decl, subject) => {
                Self::require_ability(tx, &decl, subject, None)?;
                (decl, subject)
            }
        };
        tx.bind_action_subject(subject).map_err(Error::from)?;
        let (answer, log) = super::write_in(core, (&mut *tx, view), Some(&decl), resources, write)?;
        if let DraftAuthority::Admitted(run) = authority {
            run.fence(tx, principal)?;
        }
        super::note(core, tx, principal, log.summary).map_err(Error::from)?;
        Ok(answer)
    }
    /// Seal approvals against the committed subject before any caller writes.
    fn seal(&self, core: &Arc<Core>, tx: &mut Tx, view: &ReadView) -> Result<(), Error> {
        // A receipt-only plan never authorizes a new attempt, even if the
        // key retired or a transport changed its context since the probe.
        if self.decl.approval_rule().is_some() && self.approved.is_none() {
            return Err(worth_relational::Error::StalePlan(
                worth_relational::StalePlanReason::EvidenceChanged,
            )
            .into());
        }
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
                .spend_approval(tx, proposal, self.proof, self.admission(), &work)
                .map_err(|e| {
                    if matches!(
                        e,
                        worth_relational::Error::Authz(worth_authz::Error::FreshAuthRefused { .. })
                    ) {
                        worth_query_runtime::error_from_inner(
                            worth_query_runtime::ErrorInner::StepUpRequired(
                                self.subject,
                                self.admission.map(|(_, intent)| intent),
                            ),
                        )
                    } else {
                        e.into()
                    }
                })?;
        }
        Ok(())
    }
    /// Candidate planning withholds a denial until the joint review is authorized.
    fn require_ability(
        tx: &mut Tx,
        decl: &ActionDecl,
        subject: EntityId,
        disclose_to: Option<EntityId>,
    ) -> Result<(), Error> {
        if let Some(ability) = decl.required_ability() {
            if !tx.permits(ability, subject)? {
                let principal = disclose_to.ok_or_else(Error::release_unavailable)?;
                Self::decide(decl, subject, false, principal)?;
            }
            tx.require(ability, subject);
        }
        Ok(())
    }

    /// Fences the admitted action into `tx`: decides its required ability on its subject again
    /// through the transaction's tracked facts, and requires it of the commit's seal, so a
    /// revocation landing since admission, or a grant lapsing before the seal, refuses the
    /// commit; and spends the admitted proof, so it is spent exactly when the action commits; a
    /// proof spent meanwhile refuses as missing.
    pub(crate) fn fence(&self, tx: &mut Tx, principal: EntityId) -> Result<(), Error> {
        Self::require_ability(tx, &self.decl, self.subject, Some(principal))?;
        if self.approved.is_some() {
            return Ok(());
        }
        let Some((admission, intent)) = self.admission else {
            return Ok(());
        };
        match tx.spend_fresh_auth(principal, intent, admission) {
            Ok(_) => Ok(()),
            Err(worth_relational::Error::Authz(worth_authz::Error::FreshAuthRefused {
                ..
            })) => Err(worth_query_runtime::error_from_inner(
                worth_query_runtime::ErrorInner::StepUpRequired(
                    self.subject,
                    self.admission.map(|(_, intent)| intent),
                ),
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
