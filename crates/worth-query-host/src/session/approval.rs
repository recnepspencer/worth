//! A typed action input and the case or branch contribution its reviewers saw.

use super::Session;
use crate::{
    write::{self, Acted, Draft, Run},
    Error,
};
use std::marker::PhantomData;
use worth_authz::{Ability, ApprovalSubject, FreshAuthProof};
use worth_home::ApprovalProposal;
use worth_id::BranchMergePair;
use worth_id::EntityId;
use worth_merge::ApprovalDigest;
use worth_query_decl::{lowering::ActionDecl, Action, Approves, Declares, WorthAction, WorthRow};
use worth_relational::{ActionPlan as BoundAction, ApprovalOutcome};
use worth_value::{encode_column, Value};

/// A previewed action. Keep the canonical slots private so even a non-Clone
/// input can be reviewed repeatedly and executed exactly as previewed.
pub struct ActionPlan<A> {
    subject: EntityId,
    slots: Vec<Option<Value>>,
    bound: BoundAction,
    proposal: ApprovalProposal,
    action: PhantomData<fn() -> A>,
}

impl<A: WorthAction<Basis = worth_query_decl::Latest> + WorthRow> ActionPlan<A> {
    pub fn subject(&self) -> EntityId {
        self.subject
    }
    pub fn proposal(&self) -> &ApprovalProposal {
        &self.proposal
    }
    pub fn input(&self) -> Result<A, Error> {
        Ok(A::from_slots(&self.slots)?)
    }
    /// Earliest deadline of the case and all embedded references.
    pub fn deadline(&self) -> Option<worth_query_decl::Timestamp> {
        self.proposal.case_deadline()
    }
    pub fn digest(&self) -> ApprovalDigest {
        self.proposal.digest()
    }
}

impl<P: worth_query_decl::WorthProgram> Session<P> {
    /// Bind the typed input to the subject on the current branch.
    #[inline]
    pub fn preview_action<A: Approves>(
        &self,
        subject: EntityId,
        input: A,
    ) -> Result<ActionPlan<A>, Error>
    where
        P: Declares<Action, A>,
    {
        self.inner.preview_action::<A>(subject, input)
    }
    /// Review a declared action against the whole source contribution.
    /// The row is the anchor for the action's declared ability, if any.
    #[inline]
    pub fn preview_branch_action<A: WorthAction<Basis = worth_query_decl::Latest> + WorthRow>(
        &self,
        source: crate::BranchId,
        subject: EntityId,
        input: A,
        intent: &crate::BranchIntent,
    ) -> Result<ActionPlan<A>, Error>
    where
        P: Declares<Action, A>,
    {
        self.inner
            .preview_branch_action::<A>(source, subject, input, intent)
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
    /// Disclose every required clause on the same revision as the proposal.
    #[inline]
    pub fn approval_readiness(
        &self,
        proposal: &ApprovalProposal,
    ) -> Result<crate::ApprovalReadiness, Error> {
        self.inner.approval_readiness(proposal)
    }
    /// Each attempt checks the approved plan before invoking the closure.
    /// A keyed replay returns its receipt.
    #[inline]
    pub fn act_approved<A: WorthAction<Basis = worth_query_decl::Latest> + WorthRow, R>(
        &self,
        run: Run,
        plan: &ActionPlan<A>,
        proof: Option<&FreshAuthProof>,
        mut write: impl FnMut(&mut Draft<'_, P, A>, &A) -> Result<R, Error>,
    ) -> Result<Acted<R>, Error>
    where
        P: Declares<Action, A>,
    {
        let input = plan.input()?;
        if self.branch()? != plan.proposal.subject().target() {
            return Err(worth_relational::Error::StalePlan.into());
        }
        write::act(
            &self.inner.core,
            (self.branch()?, self.reader()),
            (plan.subject, proof, None),
            Some((&plan.proposal, plan.bound)),
            run,
            &mut |draft| write(draft, &input),
            None,
        )
    }
}

impl crate::session::SessionCore {
    fn preview_action<A: Approves>(
        &self,
        subject: EntityId,
        input: A,
    ) -> Result<ActionPlan<A>, Error> {
        self.core.require_open()?;
        let slots = input.into_slots()?;
        let bound = self
            .core
            .bind_action(A::ACTION, subject, encode_column(&slots)?.as_bytes())?;
        let view = self
            .core
            .open_view(self.branch()?, self.reader(), None)?
            .view;
        let proposal =
            self.core
                .release_after(worth_home::ReleaseFence::Views(&[&view]), None, || {
                    let case = self.core.evaluate_case(&view, bound, &slots, None)?;
                    Ok::<_, Error>(ApprovalProposal::action(case))
                })?;
        Ok(ActionPlan {
            subject,
            slots,
            bound,
            proposal,
            action: PhantomData,
        })
    }

    fn preview_branch_action<A: WorthAction<Basis = worth_query_decl::Latest> + WorthRow>(
        &self,
        source: crate::BranchId,
        subject: EntityId,
        input: A,
        intent: &crate::BranchIntent,
    ) -> Result<ActionPlan<A>, Error> {
        if A::ACTION.approval_case().is_some() {
            return Err(Error::unsupported(
                A::ACTION.name(),
                "a case quorum cannot authorize a branch publication",
            ));
        }
        let target = self.branch()?;
        super::merges::require_review(&self.core, self.reader(), target, source)?;
        let slots = input.into_slots()?;
        let bound = self
            .core
            .bind_action(A::ACTION, subject, encode_column(&slots)?.as_bytes())?;
        let (proposal, _) = self.core.rel.review_branch_action(
            BranchMergePair { target, source },
            self.reader(),
            bound,
            intent,
            &self.core.review_work(),
        )?;
        Ok(ActionPlan {
            subject,
            slots,
            bound,
            proposal,
            action: PhantomData,
        })
    }

    pub(super) fn approval_readiness(
        &self,
        proposal: &ApprovalProposal,
    ) -> Result<crate::ApprovalReadiness, Error> {
        self.core.require_open()?;
        match proposal.subject() {
            ApprovalSubject::BranchSource { target, source, .. } => {
                super::merges::require_review(&self.core, self.reader(), target, source)?;
                let work = self.core.review_work();
                Ok((self.core.rel).branch_readiness(proposal, self.reader(), &work)?)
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
                            Err(Error::Relational(error))
                                if matches!(*error, worth_relational::Error::StalePlan) =>
                            {
                                if case
                                    .deadline()
                                    .is_some_and(|end| view.audience().at() >= end)
                                {
                                    crate::ReadinessReason::CaseExpired
                                } else {
                                    crate::ReadinessReason::AnswerNotCurrent
                                }
                            }
                            Err(Error::NotFound(id)) if id == case.action().entity() => {
                                crate::ReadinessReason::SubjectUnavailable
                            }
                            Err(
                                Error::NotFound(_)
                                | Error::Withheld { .. }
                                | Error::ForeignView
                                | Error::SnapshotStale { .. },
                            ) => crate::ReadinessReason::CaseUnavailable,
                            Err(error) => return Err(error),
                        };
                        let progress = crate::ApprovalProgress {
                            verdict: if matches!(
                                reason,
                                crate::ReadinessReason::AnswerNotCurrent
                                    | crate::ReadinessReason::CaseExpired
                            ) {
                                crate::GateReadiness::Fail
                            } else {
                                crate::GateReadiness::Unknown
                            },
                            reason: Some(reason),
                            approvers: Vec::new(),
                            discarded: Vec::new(),
                        };
                        Ok(crate::ApprovalReadiness {
                            approvals: vec![(case.action().rule().id(), progress)],
                            require_fresh_auth: case.action().requires_fresh_auth(),
                            ..Default::default()
                        })
                    })
            }
        }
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
        self.session.inner.approve(proposal)
    }
}

impl super::SessionCore {
    fn approve(&self, proposal: &ApprovalProposal) -> Result<Approval, Error> {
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
