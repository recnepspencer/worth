//! A typed action request (`Latest` or `Reviewed`) with authority and retry policy.
use super::{DraftCore, Repeat};
use crate::home::ApprovalProposal;
use crate::query::QueryPage;
use crate::{Error, ReviewedHead};
use std::marker::PhantomData;
use worth_authz::FreshAuthProof;
use worth_id::{BranchId, EntityId};
use worth_merge::ApprovalDigest;
use worth_query_decl::lowering::{Latest, Reviewed, WorthAction, WorthQuery, WorthRow};
use worth_relational::ActionPlan as BoundAction;
use worth_value::Value;

/// A previewed action. Keep the canonical slots private so even a non-Clone
/// input can be reviewed repeatedly and executed exactly as previewed.
pub struct ActionPlan<A: WorthAction> {
    subject: A::Subject,
    slots: Vec<Option<Value>>,
    bound: BoundAction,
    proposal: ApprovalProposal,
    action: PhantomData<fn() -> A>,
}

impl<A: WorthAction> ActionPlan<A> {
    pub(crate) fn subject_id(&self) -> EntityId {
        self.subject.into()
    }
}

impl<A: WorthAction<Basis = worth_query_decl::lowering::Latest> + WorthRow> ActionPlan<A> {
    pub(crate) fn new(
        subject: A::Subject,
        slots: Vec<Option<Value>>,
        bound: BoundAction,
        proposal: ApprovalProposal,
    ) -> Self {
        Self {
            subject,
            slots,
            bound,
            proposal,
            action: PhantomData,
        }
    }
    pub fn subject(&self) -> A::Subject {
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
        self.proposal.inner().case_deadline()
    }
    pub fn digest(&self) -> ApprovalDigest {
        self.proposal.digest()
    }
}

/// An admitted query to re-evaluate in the read set of each write attempt.
pub struct QueryCondition<'a>(
    Box<dyn FnMut(&mut DraftCore<'_>) -> Result<bool, Error> + Send + 'a>,
);

impl<'a> QueryCondition<'a> {
    pub fn new<Q: WorthQuery>(
        mut make: impl FnMut() -> Result<Q, Error> + Send + 'a,
        after: Option<crate::Cursor>,
        limit: Option<std::num::NonZeroUsize>,
        mut check: impl FnMut(&QueryPage<Q::From>) -> Result<bool, Error> + Send + 'a,
    ) -> Self {
        Self(Box::new(move |draft| {
            let page = draft.query_page(make()?, after.as_ref(), limit)?;
            check(&page)
        }))
    }
}

/// A typed action request (`fresh`, `approved`, or `reviewed`).
pub struct Run<'a, A: WorthAction> {
    input: Input<'a, A>,
    proof: Option<&'a FreshAuthProof>,
    repeat: Repeat,
    reviewed: Option<(&'a ReviewedHead, super::RunKey)>,
    precondition: Option<QueryCondition<'a>>,
    settlement_limit: Option<(worth_exec::ExecutionBudget, worth_exec::CancellationToken)>,
}

enum Input<'a, A: WorthAction> {
    Fresh(A),
    Approved(&'a ActionPlan<A>),
}

pub(crate) struct Request<'a, A> {
    pub subject: EntityId,
    pub intent: worth_authz::IntentDigest,
    pub proof: Option<&'a FreshAuthProof>,
    pub reviewed: Option<&'a ReviewedHead>,
    pub slots: Vec<Option<Value>>,
    pub approved: Option<(
        &'a worth_home::ApprovalProposal,
        worth_relational::ActionPlan,
    )>,
    pub repeat: Repeat,
    pub precondition: Option<QueryCondition<'a>>,
    pub settlement_limit: Option<(worth_exec::ExecutionBudget, worth_exec::CancellationToken)>,
    pub action: PhantomData<fn() -> A>,
}

impl<'a, A: WorthAction<Basis = Latest> + WorthRow> Run<'a, A> {
    /// Commit anew unless a request key is attached. The action's subject is
    /// derived from `input` via its declared `subject = field` (defaulting to
    /// the acting session's principal).
    pub fn fresh(input: A) -> Self {
        Self {
            input: Input::Fresh(input),
            proof: None,
            repeat: Repeat::Fresh,
            reviewed: None,
            precondition: None,
            settlement_limit: None,
        }
    }

    /// Execute exactly the subject and canonical input the reviewers saw.
    pub fn approved(plan: &'a ActionPlan<A>) -> Self {
        Self {
            input: Input::Approved(plan),
            proof: None,
            repeat: Repeat::Fresh,
            reviewed: None,
            precondition: None,
            settlement_limit: None,
        }
    }
}

impl<'a, A: WorthAction<Basis = Reviewed> + WorthRow> Run<'a, A> {
    /// Publish once on the exact revision shown to this actor under `key`.
    pub fn reviewed(head: &'a ReviewedHead, key: super::RunKey, input: A) -> Self {
        Self {
            input: Input::Fresh(input),
            proof: None,
            repeat: Repeat::Fresh,
            reviewed: Some((head, key)),
            precondition: None,
            settlement_limit: None,
        }
    }
}

impl<'a, A: WorthAction + WorthRow> Run<'a, A> {
    /// Commit at most once per branch and key.
    #[must_use]
    pub fn with_request_key(mut self, key: super::RunKey) -> Self {
        self.repeat = key.bind();
        self
    }

    /// Supply the step-up proof for this action's intent.
    #[must_use]
    pub fn with_proof(mut self, proof: &'a FreshAuthProof) -> Self {
        self.proof = Some(proof);
        self
    }

    /// Cap settlement work for this commit attempt and observe `stop` for
    /// cancellation without opening any write closure.
    #[must_use]
    pub fn limit_settlement(
        mut self,
        budget: worth_exec::ExecutionBudget,
        stop: worth_exec::CancellationToken,
    ) -> Self {
        self.settlement_limit = Some((budget, stop));
        self
    }

    /// Require a read-only declared query precondition inside each commit
    /// attempt (joining the transaction's read set, bypassed on keyed replay).
    /// Returning `Ok(false)` refuses the attempt with a precondition error.
    #[must_use]
    pub fn require_query(mut self, condition: QueryCondition<'a>) -> Self {
        self.precondition = Some(condition);
        self
    }

    pub(crate) fn resolve(
        self,
        branch: BranchId,
        actor: EntityId,
    ) -> Result<Request<'a, A>, Error> {
        let (reviewed, mut repeat) = if let Some((head, key)) = self.reviewed {
            if !matches!(self.input, Input::Fresh(_)) {
                return Err(worth_relational::Error::StalePlan.into());
            }
            (Some(head), key.reviewed::<A>()?)
        } else {
            (None, self.repeat)
        };
        let (subject, slots, approved) = match (self.input, &mut repeat) {
            (Input::Fresh(input), Repeat::Keyed { request, .. }) if !A::FIELDS.is_empty() => {
                let subject = input.subject(actor).into();
                let slots = input.into_slots()?;
                *request = worth_id::derive(
                    worth_id::Domain::KeyedReceipt,
                    &[request, worth_value::encode_column(&slots)?.as_bytes()],
                );
                (subject, slots, None)
            }
            (Input::Fresh(input), _) => {
                let subject = input.subject(actor).into();
                let slots = input.into_slots()?;
                (subject, slots, None)
            }
            (Input::Approved(plan), _) => {
                if branch != plan.proposal.inner().subject().target() {
                    return Err(worth_relational::Error::StalePlan.into());
                }
                (
                    plan.subject_id(),
                    plan.slots.clone(),
                    Some((plan.proposal.inner(), plan.bound)),
                )
            }
        };
        Ok(Request {
            intent: super::action::input_intent::<A>(subject, &slots)?,
            subject,
            proof: self.proof,
            reviewed,
            slots,
            approved,
            repeat,
            precondition: self.precondition,
            settlement_limit: self.settlement_limit,
            action: PhantomData,
        })
    }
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
        mut check: impl FnMut(&A::Output) -> Result<(), E>,
    ) -> Result<A::Output, E>
    where
        A: super::InstalledAction<P>,
        E: From<A::Refusal> + From<Error>,
    {
        if let Some((budget, stop)) = &self.settlement_limit {
            draft.limit_settlement_inner(*budget, stop.clone());
        }
        if let Some(guard) = self.precondition.as_mut()
            && !(guard.0)(&mut draft.inner)?
        {
            return Err(Error::from(worth_relational::Error::ExpectationFailed {
                entity: self.subject,
            })
            .into());
        }
        let input = A::from_slots(&self.slots).map_err(Error::from)?;
        let output = A::apply(draft, input, resources).map_err(E::from)?;
        check(&output)?;
        Ok(output)
    }
}
