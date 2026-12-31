//! A typed action request (`Latest` or `Reviewed`) with authority and retry policy.
use super::Repeat;
use crate::home::ApprovalProposal;
use crate::{Error, ReviewedHead};
use std::marker::PhantomData;
use worth_authz::FreshAuthProof;
use worth_id::{BranchId, EntityId};
use worth_merge::ApprovalDigest;
use worth_query_decl::lowering::{Latest, Reviewed, WorthAction, WorthRow};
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
    pub fn subject_id(&self) -> EntityId {
        self.subject.into()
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

/// A typed action request (`fresh`, `approved`, or `reviewed`).
pub struct Run<'a, A: WorthAction> {
    subject: EntityId,
    input: Input<'a, A>,
    proof: Option<&'a FreshAuthProof>,
    repeat: Repeat,
    reviewed: Option<(&'a ReviewedHead, super::RunKey)>,
}

enum Input<'a, A: WorthAction> {
    Fresh(A),
    Approved(&'a ActionPlan<A>),
}

pub(crate) struct Request<'a, A> {
    pub subject: EntityId,
    pub proof: Option<&'a FreshAuthProof>,
    pub reviewed: Option<&'a ReviewedHead>,
    pub input: A,
    pub approved: Option<(
        &'a worth_home::ApprovalProposal,
        worth_relational::ActionPlan,
    )>,
    pub repeat: Repeat,
}

impl<'a, A: WorthAction<Basis = Latest> + WorthRow> Run<'a, A> {
    /// Commit anew unless a request key is attached.
    pub fn fresh(subject: impl Into<EntityId>, input: A) -> Self {
        Self {
            subject: subject.into(),
            input: Input::Fresh(input),
            proof: None,
            repeat: Repeat::Fresh,
            reviewed: None,
        }
    }

    /// Execute exactly the subject and canonical input the reviewers saw.
    pub fn approved(plan: &'a ActionPlan<A>) -> Self {
        Self {
            subject: plan.subject_id(),
            input: Input::Approved(plan),
            proof: None,
            repeat: Repeat::Fresh,
            reviewed: None,
        }
    }
}

impl<'a, A: WorthAction<Basis = Reviewed> + WorthRow> Run<'a, A> {
    /// Publish once on the exact revision shown to this actor under `key`.
    pub fn reviewed(
        head: &'a ReviewedHead,
        key: super::RunKey,
        subject: impl Into<EntityId>,
        input: A,
    ) -> Self {
        Self {
            subject: subject.into(),
            input: Input::Fresh(input),
            proof: None,
            repeat: Repeat::Fresh,
            reviewed: Some((head, key)),
        }
    }
}

impl<'a, A: WorthAction + WorthRow> Run<'a, A> {
    pub fn subject(&self) -> EntityId {
        self.subject
    }

    /// Commit at most once per branch and key. Include closure captures in
    /// the application digest supplied by [crate::RunKey::with_request].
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

    pub(crate) fn resolve(self, branch: BranchId) -> Result<Request<'a, A>, Error> {
        let (reviewed, mut repeat) = if let Some((head, key)) = self.reviewed {
            if !matches!(self.input, Input::Fresh(_)) {
                return Err(worth_relational::Error::StalePlan.into());
            }
            (Some(head), key.reviewed::<A>()?)
        } else {
            (None, self.repeat)
        };
        let (input, approved) = match (self.input, &mut repeat) {
            (Input::Fresh(input), Repeat::Keyed { request, .. }) if !A::FIELDS.is_empty() => {
                let slots = input.into_slots()?;
                *request = worth_id::derive(
                    worth_id::Domain::KeyedReceipt,
                    &[request, worth_value::encode_column(&slots)?.as_bytes()],
                );
                (A::from_slots(&slots)?, None)
            }
            (Input::Fresh(input), _) => (input, None),
            (Input::Approved(plan), _) => {
                if branch != plan.proposal.inner().subject().target() {
                    return Err(worth_relational::Error::StalePlan.into());
                }
                (
                    A::from_slots(&plan.slots)?,
                    Some((plan.proposal.inner(), plan.bound)),
                )
            }
        };
        Ok(Request {
            subject: self.subject,
            proof: self.proof,
            reviewed,
            input,
            approved,
            repeat,
        })
    }
}
