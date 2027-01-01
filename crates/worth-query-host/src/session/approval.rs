//! A typed action input and the case or branch contribution its reviewers saw.

use super::Session;
use crate::home::{ApprovalProposal, ApprovalReadiness};
use crate::Error;
use crate::Plan;
use worth_authz::{Ability, ApprovalSubject};
use worth_home::ApprovalProposal as RawProposal;
use worth_id::{BranchMergePair, EntityId};
use worth_merge::ApprovalDigest;
use worth_query_decl::lowering::{Action, Declares, Latest, WorthAction};

use worth_relational::{ApprovalOutcome, ApprovalProgress, GateReadiness, ReadinessReason};

impl<P: worth_query_decl::WorthProgram> super::SessionBranches<'_, P> {
    /// Bind a standalone action to a source contribution under this
    /// branch intent. No merge is requested by this action.
    pub fn plan<A: crate::InstalledAction<P, Basis = Latest>>(
        &self,
        source: crate::BranchId,
        input: A,
    ) -> Result<Plan<A>, Error>
    where
        P: Declares<Action, A>,
    {
        let subject = input.subject(self.session.principal());
        if A::ACTION.approval_case().is_some() {
            return Err(Error::unsupported(
                A::ACTION.name(),
                "a case quorum cannot authorize a branch publication",
            ));
        }
        let target = self.session.current_branch()?;
        self.require_review(target, source)?;
        let plan = Plan::installed::<P>(
            self.core().program.name(),
            target,
            self.session.principal(),
            input,
            None,
        )?;
        let bound = self
            .core()
            .bind_action(A::ACTION, subject.into(), plan.intent())?;
        let (proposal, _) = self.core().rel.review_branch_action(
            BranchMergePair { target, source },
            self.session.reader(),
            bound,
            &self.intent,
            &self.core().review_work(),
        )?;
        Ok(plan.approved(ApprovalProposal::new(proposal), bound))
    }
}

impl crate::session::SessionCore {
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
                            .ok_or(worth_relational::Error::StalePlan(worth_relational::StalePlanReason::EvidenceChanged))?;
                        let reason = match self.core.refresh_case(&view, case, None) {
                            Ok(current) => {
                                return Ok(proposal
                                    .clone()
                                    .with_case(current)
                                    .entity_readiness(&view)?)
                            }
                            Err(ref error)
                                if matches!(worth_query_runtime::error_inner(error), worth_query_runtime::ErrorInner::Relational(r) if matches!(**r, worth_relational::Error::StalePlan(_))) =>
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

impl<P: worth_query_decl::lowering::ProgramScope> Session<P> {
    /// Freeze canonical input and evaluate any declared approval case.
    pub fn plan<A: crate::InstalledAction<P> + WorthAction<Basis = Latest>>(
        &self,
        input: A,
    ) -> Result<Plan<A>, crate::Refused>
    where
        P: Declares<Action, A>,
    {
        self.build_plan(input, None)
    }
    /// Fence a reviewed page on first execution. A retry samples a new
    /// position, while the client's representation stays the same.
    pub fn plan_reviewed_query<
        A: crate::InstalledAction<P, Basis = worth_query_decl::lowering::Reviewed>,
    >(
        &self,
        head: &crate::ReviewedHead,
        input: A,
    ) -> Result<Plan<A>, crate::Refused>
    where
        P: Declares<Action, A>,
    {
        if head.reader() != self.reader() {
            return Err(Error::release_unavailable().into());
        }
        Ok(self.build_plan(input, None)?.fence_query(*head))
    }
    pub fn plan_reviewed<
        A: crate::InstalledAction<P> + WorthAction<Basis = worth_query_decl::lowering::Reviewed>,
    >(
        &self,
        head: &crate::ReviewedHead,
        key: crate::IdempotencyKey,
        input: A,
    ) -> Result<Plan<A>, crate::Refused>
    where
        P: Declares<Action, A>,
    {
        Ok(self.build_plan(input, Some(*head))?.keyed(key))
    }
    fn build_plan<A: crate::InstalledAction<P>>(
        &self,
        input: A,
        reviewed: Option<crate::ReviewedHead>,
    ) -> Result<Plan<A>, crate::Refused> {
        let core = &self.inner.core;
        core.require_open()?;
        let branch = self.current_branch()?;
        let plan = Plan::installed::<P>(
            core.program.name(),
            branch,
            self.principal(),
            input,
            reviewed,
        )?;
        if A::ACTION.approval_case().is_none() {
            return Ok(plan);
        }
        let bound = core.bind_action(A::ACTION, plan.subject().into(), plan.intent())?;
        let view = core.open_view(branch, self.reader(), None)?.view;
        let proposal =
            core.release_after(worth_home::ReleaseFence::Views(&[&view]), None, || {
                let case = core.evaluate_case(&view, bound, plan.slots(), None)?;
                Ok::<_, Error>(ApprovalProposal::new(RawProposal::action(case)))
            })?;
        Ok(plan.approved(proposal, bound))
    }
}
