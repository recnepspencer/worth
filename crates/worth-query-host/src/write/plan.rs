//! Frozen canonical input, review evidence and admission identity of one operation.
use super::{DraftCore, IdempotencyKey, InstalledAction, Repeat};
use crate::home::ApprovalProposal;
use crate::query::QueryPage;
use crate::{Error, ReviewedHead};
use worth_authz::{FreshAuthProof, IntentDigest};
use worth_id::{BranchId, EntityId};
use worth_merge::ApprovalDigest;
use worth_query_decl::lowering::{ProgramScope, WorthAction, WorthQuery, WorthRow};
use worth_relational::ActionPlan as BoundAction;
use worth_value::Value;

type QueryGuard = std::sync::Arc<dyn Fn(&mut DraftCore<'_>) -> Result<bool, Error> + Send + Sync>;

/// Immutable canonical input. A proof can authorize only this commitment.
pub struct Plan<A: WorthAction> {
    subject: A::Subject,
    slots: Vec<Option<Value>>,
    branch: BranchId,
    program: &'static str,
    intent: IntentDigest,
    approval: Option<(ApprovalProposal, BoundAction)>,
    reviewed: Option<ReviewedHead>,
    key: Option<IdempotencyKey>,
    precondition: Option<QueryGuard>,
    settlement_limit: Option<(worth_exec::ExecutionBudget, worth_exec::CancellationToken)>,
}

impl<A: WorthAction> Clone for Plan<A> {
    fn clone(&self) -> Self {
        Self {
            subject: self.subject,
            slots: self.slots.clone(),
            branch: self.branch,
            program: self.program,
            intent: self.intent,
            approval: self.approval.clone(),
            reviewed: self.reviewed,
            key: self.key,
            precondition: self.precondition.clone(),
            settlement_limit: self.settlement_limit.clone(),
        }
    }
}

impl<A: WorthAction + WorthRow> Plan<A> {
    pub(crate) fn bind(
        program: &'static str,
        branch: BranchId,
        actor: EntityId,
        input: A,
        reviewed: Option<ReviewedHead>,
        key: Option<IdempotencyKey>,
    ) -> Result<Self, Error> {
        let subject = input.subject(actor);
        let slots = input.into_slots()?;
        let intent = worth_query_runtime::plan_intent(
            program,
            A::ACTION,
            subject.into(),
            worth_value::encode_column(&slots)?.as_bytes(),
            reviewed.map(|head| head.position().head().to_bytes()),
            reviewed.map(|head| head.read_digest()),
        );
        Ok(Self {
            subject,
            slots,
            branch,
            program,
            intent,
            approval: None,
            reviewed,
            key,
            precondition: None,
            settlement_limit: None,
        })
    }
    pub(crate) fn installed<P: ProgramScope>(
        program: &'static str,
        branch: BranchId,
        actor: EntityId,
        input: A,
        reviewed: Option<ReviewedHead>,
    ) -> Result<Self, Error>
    where
        A: InstalledAction<P>,
    {
        let key = input.once_per()?.map(|part| {
            IdempotencyKey::unbounded(worth_id::derive(
                worth_id::Domain::ActionPlan,
                &[
                    b"once-per/v1",
                    program.as_bytes(),
                    A::ACTION.name().as_bytes(),
                    &part,
                ],
            ))
        });
        Self::bind(program, branch, actor, input, reviewed, key)
    }
    pub(crate) fn approved(mut self, proposal: ApprovalProposal, bound: BoundAction) -> Self {
        self.intent = proposal.intent();
        self.approval = Some((proposal, bound));
        self
    }
    pub fn subject(&self) -> A::Subject {
        self.subject
    }
    pub fn proposal(&self) -> Result<&ApprovalProposal, Error> {
        self.approval
            .as_ref()
            .map(|(p, _)| p)
            .ok_or_else(|| Error::from(worth_relational::Error::StalePlan))
    }
    pub fn input(&self) -> Result<A, Error> {
        Ok(A::from_slots(&self.slots)?)
    }
    pub(crate) fn slots(&self) -> &Vec<Option<Value>> {
        &self.slots
    }
    pub fn deadline(&self) -> Option<worth_query_decl::Timestamp> {
        self.approval.as_ref()?.0.inner().case_deadline()
    }
    pub fn digest(&self) -> ApprovalDigest {
        ApprovalDigest::from_bytes(*self.intent.as_bytes())
    }
    pub fn intent(&self) -> IntentDigest {
        self.intent
    }
    #[must_use]
    pub fn keyed(mut self, key: IdempotencyKey) -> Self {
        self.key.get_or_insert(key);
        self
    }
    #[must_use]
    pub fn limit_settlement(
        mut self,
        budget: worth_exec::ExecutionBudget,
        stop: worth_exec::CancellationToken,
    ) -> Self {
        self.settlement_limit = Some((budget, stop));
        self
    }
    /// Join a precondition to the attempt's read set, bypassing it on replay.
    #[must_use]
    pub fn require_query<Q: WorthQuery>(
        mut self,
        make_query: impl Fn() -> Result<Q, Error> + Send + Sync + 'static,
        check: impl Fn(&QueryPage<Q::From>) -> Result<bool, Error> + Send + Sync + 'static,
    ) -> Self {
        self.precondition = Some(std::sync::Arc::new(move |draft| {
            check(&draft.query(make_query()?)?)
        }));
        self
    }
    pub(crate) fn resolve<'a>(
        &'a self,
        program: &str,
        branch: BranchId,
        proof: Option<&'a FreshAuthProof>,
    ) -> Result<Request<'a, A>, Error> {
        if program != self.program || branch != self.branch {
            return Err(worth_relational::Error::StalePlan.into());
        }
        Ok(Request {
            plan: self,
            subject: self.subject.into(),
            proof,
            reviewed: self.reviewed.as_ref(),
            approved: self.approval.as_ref().map(|(p, b)| (p.inner(), *b)),
            repeat: self.key.map_or(Repeat::Fresh, |key| Repeat::Keyed {
                key,
                request: *self.intent.as_bytes(),
            }),
        })
    }
}

pub(crate) struct Request<'a, A: WorthAction> {
    pub plan: &'a Plan<A>,
    pub subject: EntityId,
    pub proof: Option<&'a FreshAuthProof>,
    pub reviewed: Option<&'a ReviewedHead>,
    pub approved: Option<(&'a worth_home::ApprovalProposal, BoundAction)>,
    pub repeat: Repeat,
}
impl<A: WorthAction + WorthRow> Request<'_, A> {
    /// Shared execution body for `Session::act*`, `WorkspaceGesture::act`,
    /// `preview`, and `prepare_preview`: applies `settlement_limit`, runs any
    /// read-only query precondition, decodes canonical slots, runs `A::apply`,
    /// and validates the output before commit.
    pub(crate) fn apply<P: worth_query_decl::lowering::ProgramScope, E>(
        &mut self,
        draft: &mut super::Draft<'_, P, A>,
        resources: &P::Resources,
        mut check: impl FnMut(&A::Made) -> Result<(), E>,
    ) -> Result<A::Made, E>
    where
        A: super::InstalledAction<P>,
        E: From<A::Refusal> + From<Error>,
    {
        if let Some((budget, stop)) = &self.plan.settlement_limit {
            draft.limit_settlement_inner(*budget, stop.clone());
        }
        if let Some(guard) = self.plan.precondition.as_ref()
            && !guard(&mut draft.inner)?
        {
            return Err(Error::from(worth_relational::Error::ExpectationFailed {
                entity: self.subject,
            })
            .into());
        }
        let input = A::from_slots(&self.plan.slots).map_err(Error::from)?;
        let output = A::apply(draft, input, resources).map_err(E::from)?;
        check(&output)?;
        Ok(output)
    }
}
