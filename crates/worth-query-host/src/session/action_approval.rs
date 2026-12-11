//! Typed inputs for pre-execution action approvals.

use worth_authz::FreshAuthProof;
use worth_id::EntityId;
use worth_query_decl::{ActionPlanDigest, Declares, WorthAction, WorthRow};
use worth_relational::{ActionPlan, ActionReadiness};
use worth_value::encode_column;

use super::Session;
use crate::lifecycle::FrontDoorOp;
use crate::write::{self, Acted, Draft, Run};
use crate::Error;

impl<P> Session<P> {
    /// Bind the typed input to the subject on the current branch.
    pub fn preview_action<A: WorthAction + WorthRow>(
        &self,
        subject: EntityId,
        input: A,
    ) -> Result<ActionPlanDigest, Error>
    where
        P: Declares<A>,
    {
        self.core.admit(FrontDoorOp::Read)?;
        let plan =
            self.action_plan::<A>(subject, encode_column(&input.into_slots()?)?.as_bytes())?;
        let view = self
            .core
            .open_view(self.branch()?, self.reader(), None)?
            .view;
        Ok(ActionPlanDigest::from_bytes(view.preview_action(&plan)?))
    }

    /// Replace this principal's approval only if the submitted plan is current.
    pub fn approve_action<A: WorthAction + WorthRow>(
        &self,
        subject: EntityId,
        input: A,
        expected: ActionPlanDigest,
    ) -> Result<(), Error>
    where
        P: Declares<A>,
    {
        self.core.admit(FrontDoorOp::Act)?;
        let branch = self.branch()?;
        let plan =
            self.action_plan::<A>(subject, encode_column(&input.into_slots()?)?.as_bytes())?;
        let view = self
            .core
            .open_view(branch, write::writer(self.reader()), None)?
            .view;
        if !view.exists(subject)? {
            return Err(Error::NotFound(subject));
        }
        self.core.rel.record_action_approval(
            branch,
            self.principal(),
            &plan,
            expected.to_bytes(),
        )?;
        Ok(())
    }

    /// The recorded approvals of this action, disclosed at one head.
    pub fn action_readiness_for<A: WorthAction + WorthRow>(
        &self,
        subject: EntityId,
        input: A,
        expected: ActionPlanDigest,
    ) -> Result<ActionReadiness, Error>
    where
        P: Declares<A>,
    {
        self.core.admit(FrontDoorOp::Read)?;
        let plan =
            self.action_plan::<A>(subject, encode_column(&input.into_slots()?)?.as_bytes())?;
        let view = self
            .core
            .open_view(self.branch()?, self.reader(), None)?
            .view;
        Ok(view.action_readiness_for(&plan, expected.to_bytes())?)
    }

    /// Execute with the approved input. Each transaction attempt checks
    /// the plan before invoking the closure. A replay returns its receipt.
    pub fn act_approved<A: WorthAction + WorthRow, R>(
        &self,
        run: Run,
        subject: EntityId,
        input: A,
        expected: ActionPlanDigest,
        proof: Option<&FreshAuthProof>,
        mut write: impl FnMut(&mut Draft<'_, P, A>, &A) -> Result<R, Error>,
    ) -> Result<Acted<R>, Error>
    where
        P: Declares<A>,
    {
        let slots = input.into_slots()?;
        let plan = self.action_plan::<A>(subject, encode_column(&slots)?.as_bytes())?;
        let input = A::from_slots(&slots)?;
        let target = (self.branch()?, self.reader());
        write::act(
            &self.core,
            target,
            (subject, proof),
            Some((plan, expected.to_bytes())),
            run,
            |draft| write(draft, &input),
        )
    }

    fn action_plan<A: WorthAction>(
        &self,
        subject: EntityId,
        payload: &[u8],
    ) -> Result<ActionPlan, Error> {
        let decl = A::ACTION;
        let rule = decl.approval_rule().ok_or(Error::unsupported(
            decl.name(),
            "the action declares no quorum",
        ))?;
        let rule = self.core.lowered.approval(&rule)?;
        Ok(ActionPlan::new(
            decl.name(),
            decl.version(),
            subject,
            payload,
            rule,
        ))
    }
}
