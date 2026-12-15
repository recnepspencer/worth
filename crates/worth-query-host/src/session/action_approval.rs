//! A typed action input and the subject revision its reviewers saw.

use std::marker::PhantomData;

use worth_authz::{Ability, FreshAuthProof};
use worth_id::EntityId;
use worth_query_decl::{Action, ActionDecl, ActionPlanDigest, Declares, WorthAction, WorthRow};
use worth_relational::{ActionPlan as BoundAction, ActionReadiness, ApprovalOutcome};
use worth_value::{encode_column, Value};

use super::Session;
use crate::lifecycle::FrontDoorOp;
use crate::write::{self, Acted, Draft, Run};
use crate::Error;

/// A previewed action. Keep the canonical slots private so even a non-Clone
/// input can be reviewed repeatedly and executed exactly as previewed.
pub struct ActionPlan<A> {
    subject: EntityId,
    slots: Vec<Option<Value>>,
    bound: BoundAction,
    digest: ActionPlanDigest,
    action: PhantomData<fn() -> A>,
}

impl<A: WorthAction + WorthRow> ActionPlan<A> {
    pub fn subject(&self) -> EntityId {
        self.subject
    }

    pub fn input(&self) -> Result<A, Error> {
        Ok(A::from_slots(&self.slots)?)
    }

    pub fn digest(&self) -> ActionPlanDigest {
        self.digest
    }
}

impl<P> Session<P> {
    /// Bind the typed input to the subject on the current branch.
    pub fn preview_action<A: WorthAction + WorthRow>(
        &self,
        subject: EntityId,
        input: A,
    ) -> Result<ActionPlan<A>, Error>
    where
        P: Declares<Action, A>,
    {
        self.core.admit(FrontDoorOp::Read)?;
        let slots = input.into_slots()?;
        let bound = self.bind_action(A::ACTION, subject, encode_column(&slots)?.as_bytes())?;
        let view = self
            .core
            .open_view(self.branch()?, self.reader(), None)?
            .view;
        let digest = self
            .core
            .release_through(&view, || view.preview_action(&bound))?;
        let digest = ActionPlanDigest::from_bytes(digest);
        Ok(ActionPlan {
            subject,
            slots,
            bound,
            digest,
            action: PhantomData,
        })
    }

    fn bind_action(
        &self,
        decl: ActionDecl,
        subject: EntityId,
        payload: &[u8],
    ) -> Result<BoundAction, Error> {
        let rule = decl.approval_rule().ok_or(Error::unsupported(
            decl.name(),
            "the action declares no quorum",
        ))?;
        Ok(BoundAction::new(
            decl.name(),
            decl.version(),
            subject,
            payload,
            (self.core.lowered).approval(&rule, self.core.program.parts().entities)?,
        ))
    }

    /// Replace only this principal's vote and report how it counted at that write.
    pub fn approve_action<A: WorthAction + WorthRow>(
        &self,
        plan: &ActionPlan<A>,
    ) -> Result<ApprovalOutcome, Error>
    where
        P: Declares<Action, A>,
    {
        self.core.admit(FrontDoorOp::Act)?;
        let branch = self.branch()?;
        self.core
            .require(branch, write::writer(self.reader()), Ability::Enter)?;
        Ok(self.core.rel.record_action_approval(
            branch,
            self.principal(),
            &plan.bound,
            plan.digest.to_bytes(),
        )?)
    }

    /// The recorded approvals of this action, disclosed at one head.
    pub fn action_readiness_for<A: WorthAction + WorthRow>(
        &self,
        plan: &ActionPlan<A>,
    ) -> Result<ActionReadiness, Error>
    where
        P: Declares<Action, A>,
    {
        self.core.admit(FrontDoorOp::Read)?;
        let view = self
            .core
            .open_view(self.branch()?, self.reader(), None)?
            .view;
        self.core.release_through(&view, || {
            view.action_readiness_for(&plan.bound, plan.digest.to_bytes())
        })
    }

    /// Each attempt checks the approved plan before invoking the closure.
    /// A keyed replay returns its receipt.
    pub fn act_approved<A: WorthAction + WorthRow, R>(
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
        write::act(
            &self.core,
            (self.branch()?, self.reader()),
            (plan.subject, proof),
            Some((plan.bound, plan.digest.to_bytes())),
            run,
            |draft| write(draft, &input),
        )
    }
}
