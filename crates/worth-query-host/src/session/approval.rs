//! A typed action input and the case or branch contribution its reviewers saw.

use super::Session;
use crate::home::{ApprovalProposal, ApprovalReadiness};
use crate::ActionPlan;
use crate::Error;
use worth_authz::{Ability, ApprovalSubject};
use worth_home::ApprovalProposal as RawProposal;
use worth_id::BranchMergePair;
use worth_id::EntityId;
use worth_merge::ApprovalDigest;
use worth_query_decl::lowering::{
    Action, ActionDecl, Approves, Declares, Latest, WorthAction, WorthApprovalCase, WorthRow,
};
use worth_query_decl::EntityRef;
use worth_relational::{
    ActionPlan as BoundAction, ApprovalOutcome, ApprovalProgress, GateReadiness, ReadinessReason,
};
use worth_value::encode_column;

impl<P: worth_query_decl::lowering::ProgramScope> Session<P> {
    /// The ordinary step-up intent for this exact typed action and its declared subject.
    /// For quorum actions use the reviewed proposal's intent.
    pub fn action_intent<A: WorthAction + WorthRow>(
        &self,
        input: A,
    ) -> Result<worth_authz::IntentDigest, Error>
    where
        P: Declares<Action, A>,
    {
        let subject = input.subject(self.principal()).into();
        crate::write::action_intent(&self.inner.core, A::ACTION, subject, &input.into_slots()?)
    }
}

impl<P: worth_query_decl::WorthProgram> Session<P> {
    /// Bind the typed input to its declared `subject = field` on the current branch.
    #[inline]
    pub fn plan_action<A: Approves>(&self, input: A) -> Result<ActionPlan<A>, Error>
    where
        P: Declares<Action, A>,
    {
        let subject = input.subject(self.principal());
        self.inner.plan_action::<A>(subject, input)
    }
    /// Review a declared action against the whole source contribution.
    /// The action's declared subject is the anchor for its required ability, if any.
    #[inline]
    pub(crate) fn plan_branch_action_inner<A: WorthAction<Basis = Latest> + WorthRow>(
        &self,
        source: crate::BranchId,
        input: A,
        intent: &crate::BranchIntent,
    ) -> Result<ActionPlan<A>, Error>
    where
        P: Declares<Action, A>,
    {
        let subject = input.subject(self.principal());
        self.inner
            .plan_branch_action::<A>(source, subject, input, intent)
    }
    #[inline]
    pub(super) fn bind_action(
        &self,
        decl: ActionDecl,
        subject: EntityId,
        payload: &[u8],
    ) -> Result<BoundAction, Error> {
        self.inner.core.bind_action(decl, subject, payload)
    }
}

impl crate::session::SessionCore {
    fn plan_action<A: Approves>(
        &self,
        subject: EntityRef<<A::Case as WorthApprovalCase>::Subject>,
        input: A,
    ) -> Result<ActionPlan<A>, Error> {
        self.core.require_open()?;
        let slots = input.into_slots()?;
        let bound =
            self.core
                .bind_action(A::ACTION, subject.id(), encode_column(&slots)?.as_bytes())?;
        let view = self
            .core
            .open_view(self.branch()?, self.reader(), None)?
            .view;
        let proposal =
            self.core
                .release_after(worth_home::ReleaseFence::Views(&[&view]), None, || {
                    let case = self.core.evaluate_case(&view, bound, &slots, None)?;
                    Ok::<_, Error>(ApprovalProposal::new(RawProposal::action(case)))
                })?;
        Ok(ActionPlan::new(subject, slots, bound, proposal))
    }

    fn plan_branch_action<A: WorthAction<Basis = worth_query_decl::lowering::Latest> + WorthRow>(
        &self,
        source: crate::BranchId,
        subject: A::Subject,
        input: A,
        intent: &crate::BranchIntent,
    ) -> Result<ActionPlan<A>, Error>
    where
        A::Subject: Copy + Into<EntityId>,
    {
        if A::ACTION.approval_case().is_some() {
            return Err(Error::unsupported(
                A::ACTION.name(),
                "a case quorum cannot authorize a branch publication",
            ));
        }
        let target = self.branch()?;
        super::merges::require_review(&self.core, self.reader(), target, source)?;
        let slots = input.into_slots()?;
        let bound =
            self.core
                .bind_action(A::ACTION, subject.into(), encode_column(&slots)?.as_bytes())?;
        let (proposal, _) = self.core.rel.review_branch_action(
            BranchMergePair { target, source },
            self.reader(),
            bound,
            intent,
            &self.core.review_work(),
        )?;
        Ok(ActionPlan::new(
            subject,
            slots,
            bound,
            ApprovalProposal::new(proposal),
        ))
    }

    pub(crate) fn approval_readiness(
        &self,
        proposal: &RawProposal,
    ) -> Result<ApprovalReadiness, Error> {
        self.core.require_open()?;
        let raw = match proposal.subject() {
            ApprovalSubject::BranchSource { target, source, .. } => {
                super::merges::require_review(&self.core, self.reader(), target, source)?;
                let work = self.core.review_work();
                (self.core.rel).branch_readiness(proposal, self.reader(), &work)?
            }
            ApprovalSubject::Entity { branch, .. } => {
                let view = self.core.open_view(branch, self.reader(), None)?.view;
                self.core
                    .release_after(worth_home::ReleaseFence::Views(&[&view]), None, || {
                        let case = self
                            .core
                            .rel
                            .reviewed_case(proposal)?
                            .ok_or(worth_relational::Error::StalePlan)?;
                        let reason = match self.core.refresh_case(&view, case, None) {
                            Ok(current) => {
                                return Ok(proposal
                                    .clone()
                                    .with_case(current)
                                    .entity_readiness(&view)?)
                            }
                            Err(ref error)
                                if matches!(worth_query_runtime::error_inner(error), worth_query_runtime::ErrorInner::Relational(r) if matches!(**r, worth_relational::Error::StalePlan)) =>
                            {
                                if case
                                    .deadline()
                                    .is_some_and(|end| view.audience().at() >= end)
                                {
                                    ReadinessReason::CaseExpired
                                } else {
                                    ReadinessReason::AnswerNotCurrent
                                }
                            }
                            Err(ref error) if error.not_found() == Some(case.action().entity()) => {
                                ReadinessReason::SubjectUnavailable
                            }
                            Err(ref error)
                                if matches!(
                                    worth_query_runtime::error_inner(error),
                                    worth_query_runtime::ErrorInner::NotFound(_)
                                        | worth_query_runtime::ErrorInner::Withheld { .. }
                                        | worth_query_runtime::ErrorInner::ForeignView
                                        | worth_query_runtime::ErrorInner::SnapshotStale { .. }
                                ) =>
                            {
                                ReadinessReason::CaseUnavailable
                            }
                            Err(error) => return Err(error),
                        };
                        let progress = ApprovalProgress {
                            verdict: if matches!(
                                reason,
                                ReadinessReason::AnswerNotCurrent | ReadinessReason::CaseExpired
                            ) {
                                GateReadiness::Fail
                            } else {
                                GateReadiness::Unknown
                            },
                            reason: Some(reason),
                            approvers: Vec::new(),
                            discarded: Vec::new(),
                        };
                        Ok(worth_home::ApprovalReadiness {
                            approvals: vec![(case.action().rule().id(), progress)],
                            require_fresh_auth: case.action().requires_fresh_auth(),
                            ..Default::default()
                        })
                    })?
            }
        };
        Ok(ApprovalReadiness::new(raw))
    }
}

/// A receipt for a vote cast by the authenticated principal.
#[derive(Clone, Debug, Eq, PartialEq)]
// v2-guard: plain-data
pub struct Approval {
    pub(super) subject: ApprovalSubject,
    pub(super) digest: ApprovalDigest,
    pub(super) approver: EntityId,
    outcome: ApprovalOutcome,
}

impl Approval {
    /// The result recorded when the principal voted.
    pub fn outcome(&self) -> ApprovalOutcome {
        self.outcome
    }

    pub fn digest(&self) -> ApprovalDigest {
        self.digest
    }
    pub fn approver(&self) -> EntityId {
        self.approver
    }
}

impl<P: worth_query_decl::WorthProgram> super::SessionBranches<'_, P> {
    /// Validate and replace exactly one vote against the current authority.
    #[inline]
    pub fn approve(&self, proposal: &ApprovalProposal) -> Result<Approval, Error> {
        self.session.inner.approve(proposal.inner())
    }
    /// Disclose every required clause on the same revision as the proposal.
    #[inline]
    pub fn approval_readiness(
        &self,
        proposal: &ApprovalProposal,
    ) -> Result<ApprovalReadiness, Error> {
        self.session.inner.approval_readiness(proposal.inner())
    }
}

impl super::SessionCore {
    fn approve(&self, proposal: &RawProposal) -> Result<Approval, Error> {
        let subject = proposal.subject();
        match subject {
            ApprovalSubject::Entity { branch, .. } => {
                self.require_branch(branch, Ability::Enter)?
            }
            ApprovalSubject::BranchSource { target, source, .. } => {
                self.require_branch(target, Ability::Approve)?;
                self.require_branch(source, Ability::Enter)?;
            }
        }
        let approver = self.principal();
        let refreshed;
        let proposal = if let Some(case) = self.core.rel.reviewed_case(proposal)? {
            let view = self
                .core
                .open_view(subject.target(), self.reader(), None)?
                .view;
            let current =
                self.core
                    .release_after(worth_home::ReleaseFence::Views(&[&view]), None, || {
                        self.core.refresh_case(&view, case, None)
                    })?;
            refreshed = proposal.clone().with_case(current);
            &refreshed
        } else {
            proposal
        };
        let outcome = self.core.rel.record_approval(self.reader(), proposal)?;
        Ok(Approval {
            subject,
            digest: proposal.digest(),
            approver,
            outcome,
        })
    }
}
