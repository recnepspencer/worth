//! Frozen canonical input, review evidence and admission identity of one operation.
use super::{DraftCore, InstalledAction, Repeat};
use crate::home::ApprovalProposal;
use crate::query::QueryPage;
use crate::{Error, ReviewedHead};
use worth_authz::{FreshAuthProof, IntentDigest};
use worth_id::{BranchId, EntityId};
use worth_merge::ApprovalDigest;
use worth_query_decl::lowering::{
    Approves, PageSpec, ProgramScope, WorthAction, WorthProducer, WorthRow,
};
use worth_relational::ActionPlan as BoundAction;
use worth_value::Value;

/// A page predicate evaluated inside each fresh write attempt.
#[derive(Clone)]
pub struct QueryCondition(
    std::sync::Arc<dyn Fn(&mut DraftCore<'_>) -> Result<bool, Error> + Send + Sync>,
);
impl QueryCondition {
    pub fn new<Q: PageSpec>(
        make: impl Fn() -> Result<Q, Error> + Send + Sync + 'static,
        after: Option<crate::Cursor>,
        limit: Option<std::num::NonZeroUsize>,
        check: impl Fn(&QueryPage<Q::From>) -> Result<bool, Error> + Send + Sync + 'static,
    ) -> Self {
        Self(std::sync::Arc::new(move |draft| {
            let page = draft.query_page(make()?, after.as_ref(), limit)?;
            check(&page)
        }))
    }
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum RetryPolicy {
    Fresh,
    OncePer,
    Replayable,
    ConflictingKeys,
}
#[derive(Clone)]
enum Retry {
    Explicit(super::IdempotencyKey),
    Declared(Vec<u8>),
}

/// Immutable canonical input. A proof can authorize only this commitment.
pub struct Plan<A: WorthAction> {
    subject: A::Subject,
    slots: Vec<Option<Value>>,
    branch: BranchId,
    program: &'static str,
    input_intent: IntentDigest,
    intent: IntentDigest,
    approval: Option<(ApprovalProposal, BoundAction)>,
    reviewed: Option<ReviewedHead>,
    key: Option<Retry>,
    retry: RetryPolicy,
    receipt_context: Option<[u8; 32]>,
    query_fence: Option<ReviewedHead>,
    precondition: Option<QueryCondition>,
    settlement_limit: Option<(worth_exec::ExecutionBudget, worth_exec::CancellationToken)>,
}

impl<A: WorthAction> Clone for Plan<A> {
    fn clone(&self) -> Self {
        Self {
            subject: self.subject,
            slots: self.slots.clone(),
            branch: self.branch,
            program: self.program,
            input_intent: self.input_intent,
            intent: self.intent,
            approval: self.approval.clone(),
            reviewed: self.reviewed,
            key: self.key.clone(),
            retry: self.retry,
            receipt_context: self.receipt_context,
            query_fence: self.query_fence,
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
            input_intent: intent,
            intent,
            approval: None,
            reviewed,
            key: None,
            retry: RetryPolicy::Fresh,
            receipt_context: None,
            query_fence: None,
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
        let key = input.once_per()?.map(Retry::Declared);
        if A::ACTION.declares_once_per() && key.is_none() {
            return Err(Error::unsupported(
                A::ACTION.name(),
                "missing declared once_per key",
            ));
        }
        let mut plan = Self::bind(program, branch, actor, input, reviewed)?;
        if let Some(key) = key {
            plan.key = Some(key);
            plan.retry = RetryPolicy::OncePer;
        }
        Ok(plan)
    }
    pub(crate) fn approved(mut self, proposal: ApprovalProposal, bound: BoundAction) -> Self {
        self.intent = proposal.intent();
        self.approval = Some((proposal, bound));
        self
    }
    pub fn branch(&self) -> BranchId {
        self.branch
    }
    pub fn reviewed_head(&self) -> Option<&ReviewedHead> {
        self.reviewed.as_ref()
    }
    pub fn retry_policy(&self) -> RetryPolicy {
        self.retry
    }
    pub fn subject(&self) -> A::Subject {
        self.subject
    }
    pub fn proposal(&self) -> Result<&ApprovalProposal, Error> {
        self.approval.as_ref().map(|(p, _)| p).ok_or_else(|| {
            Error::from(worth_relational::Error::StalePlan(
                worth_relational::StalePlanReason::EvidenceChanged,
            ))
        })
    }
    pub fn input(&self) -> Result<A, Error> {
        Ok(A::from_slots(&self.slots)?)
    }
    pub(crate) fn slots(&self) -> &Vec<Option<Value>> {
        &self.slots
    }
    /// The disclosed output evaluated on the reviewed head.
    pub fn review(&self) -> Result<<A::Review as WorthProducer>::Output, Error>
    where
        A: Approves,
    {
        let slots =
            self.proposal()?
                .inner()
                .review_output()
                .ok_or(worth_relational::Error::StalePlan(
                    worth_relational::StalePlanReason::EvidenceChanged,
                ))?;
        Ok(WorthRow::from_slots(slots)?)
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
    pub fn keyed(mut self, key: super::IdempotencyKey) -> Self {
        match self.retry {
            RetryPolicy::Fresh => {
                self.key = Some(Retry::Explicit(key));
                self.retry = RetryPolicy::Replayable;
            }
            RetryPolicy::Replayable if !matches!(self.key, Some(Retry::Explicit(first)) if first == key) => {
                self.retry = RetryPolicy::ConflictingKeys
            }
            RetryPolicy::Replayable | RetryPolicy::OncePer | RetryPolicy::ConflictingKeys => {}
        }
        self
    }
    /// Bind the representation and route to a transport retry. The typed
    /// action commitment still determines the authorized write.
    #[must_use]
    pub fn receipt_context(mut self, context: [u8; 32]) -> Self {
        self.receipt_context = Some(context);
        self
    }

    /// Probe a committed request before evaluating a review that the action
    /// itself may have changed. A miss restores the original action intent.
    pub(crate) fn answered(
        &mut self,
        core: &crate::home::Core,
        reader: worth_relational::Reader,
        digest: ApprovalDigest,
    ) -> Result<bool, Error> {
        self.intent = IntentDigest::new(digest.to_bytes());
        let request = self.resolve(self.program, self.branch, reader, None)?;
        let Some(Repeat { key, request, .. }) = request.repeat else {
            self.intent = self.input_intent;
            return Ok(false);
        };
        let answered = core.rel.answered_action(
            self.branch,
            reader,
            key.raw(),
            request,
            key.issued(),
            A::ACTION
                .required_ability()
                .map(|ability| (ability, self.subject.into())),
        )?;
        if !answered {
            self.intent = self.input_intent;
        }
        Ok(answered)
    }

    fn receipt_digest(&self) -> [u8; 32] {
        let bound;
        let intent = if A::ACTION.reviewing().is_some() {
            bound = worth_id::derive(
                worth_id::Domain::KeyedReceipt,
                &[self.input_intent.as_bytes(), self.intent.as_bytes()],
            );
            &bound
        } else {
            self.intent.as_bytes()
        };
        self.receipt_context.map_or(*intent, |context| {
            worth_id::derive(worth_id::Domain::KeyedReceipt, &[intent, &context])
        })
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
    pub fn require_query(mut self, condition: QueryCondition) -> Self {
        self.precondition = Some(condition);
        self
    }
    pub(crate) fn fence_query(mut self, head: ReviewedHead) -> Self {
        self.query_fence = Some(head);
        self
    }
    pub(crate) fn resolve<'a>(
        &'a self,
        program: &str,
        branch: BranchId,
        reader: worth_relational::Reader,
        proof: Option<&'a FreshAuthProof>,
    ) -> Result<Request<'a, A>, Error> {
        if program != self.program || branch != self.branch {
            return Err(worth_relational::Error::StalePlan(
                worth_relational::StalePlanReason::WrongBranch,
            )
            .into());
        }
        if Into::<EntityId>::into(self.input()?.subject(reader.principal())) != self.subject.into()
        {
            return Err(worth_relational::Error::StalePlan(
                worth_relational::StalePlanReason::EvidenceChanged,
            )
            .into());
        }
        if let Some(head) = self.query_fence
            && (head.reader() != reader || self.precondition.is_none())
        {
            return Err(worth_relational::Error::StalePlan(
                worth_relational::StalePlanReason::EvidenceChanged,
            )
            .into());
        }
        if self.retry == RetryPolicy::ConflictingKeys {
            return Err(crate::Refused::IdempotencyConflict {}.into());
        }
        let repeat = self.key.as_ref().map(|retry| {
            let mut key = match retry {
                Retry::Explicit(key) => *key,
                Retry::Declared(part) => super::IdempotencyKey::unbounded(worth_id::derive(
                    worth_id::Domain::ActionPlan,
                    &[
                        b"once-per/v1",
                        &reader.principal().to_le_bytes(),
                        self.program.as_bytes(),
                        A::ACTION.name().as_bytes(),
                        part,
                    ],
                )),
            };
            if self.query_fence.is_some() {
                let purpose = reader.purpose().map(|p| p.get().to_le_bytes());
                key.raw = worth_id::derive(
                    worth_id::Domain::QueryReviewKey,
                    &[
                        &key.raw,
                        &reader.principal().to_le_bytes(),
                        purpose.as_slice().as_flattened(),
                    ],
                );
            }
            Repeat {
                key,
                intent: *self.intent.as_bytes(),
                request: self.receipt_digest(),
            }
        });
        Ok(Request {
            plan: self,
            subject: self.subject.into(),
            proof,
            reviewed: self.reviewed.as_ref(),
            approved: self.approval.as_ref().map(|(p, b)| (p.inner(), *b)),
            repeat,
        })
    }
}

pub(crate) struct Request<'a, A: WorthAction> {
    pub plan: &'a Plan<A>,
    pub subject: EntityId,
    pub proof: Option<&'a FreshAuthProof>,
    pub reviewed: Option<&'a ReviewedHead>,
    pub approved: Option<(&'a worth_home::ApprovalProposal, BoundAction)>,
    pub repeat: Option<Repeat>,
}
impl<A: WorthAction + WorthRow> Request<'_, A> {
    /// A replay skips InstalledAction::apply, so check the door before lookup.
    pub(crate) fn require_ordinary<P: ProgramScope>(&self) -> Result<(), Error>
    where
        A: InstalledAction<P>,
    {
        if A::REQUIRES_PREPARATION {
            return Err(Error::unsupported(
                A::ACTION.name(),
                "use Session::execute_prepared or Session::with_prepared for this action",
            ));
        }
        Ok(())
    }

    // Keyed reviews pass their position to Home for receipt-first admission.
    // Unkeyed reviews carry the position as a query fence instead.
    pub(crate) fn check_preparation_head(
        &self,
        head: worth_relational::BranchHead,
    ) -> Result<(), Error> {
        if let Some(expected) = self.plan.query_fence
            && *expected.position() != head
        {
            return Err(worth_relational::Error::HeadMoved {
                branch: self.plan.branch,
                heads: Some(Box::new((*expected.position(), head))),
            }
            .into());
        }
        Ok(())
    }

    /// Apply the same limits, head fences, query preconditions and canonical
    /// decoding before ordinary, staged and prepared handlers.
    pub(crate) fn apply<P: worth_query_decl::lowering::ProgramScope, E>(
        &self,
        draft: &mut super::Draft<'_, P, A>,
        prepared: Option<(&super::ActionRun<'_>, &ReviewedHead)>,
        apply: impl FnOnce(&mut super::Draft<'_, P, A>, A) -> Result<A::Made, E>,
    ) -> Result<A::Made, E>
    where
        A: super::InstalledAction<P>,
        E: From<A::Refusal> + From<Error>,
    {
        if let Some((budget, stop)) = &self.plan.settlement_limit {
            draft.limit_settlement_inner(*budget, stop.clone());
        }
        if let Some((action, _)) = prepared {
            action.check_preparation(draft.inner.view)?;
        }
        if let Some(head) = prepared
            .map(|(_, head)| head)
            .or(self.plan.query_fence.as_ref())
        {
            draft
                .inner
                .tx
                .expect_head(head.position())
                .map_err(Error::from)?;
        }
        if let Some(guard) = self.plan.precondition.as_ref()
            && !(guard.0)(&mut draft.inner)?
        {
            return Err(Error::from(worth_relational::Error::ExpectationFailed {
                entity: self.subject,
            })
            .into());
        }
        let input = A::from_slots(&self.plan.slots).map_err(Error::from)?;
        apply(draft, input)
    }
}
