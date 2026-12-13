use super::approval::recorded;
use super::{Error, Home};
use worth_authz::Audience;
use worth_id::{BranchId, EntityId};
use worth_relational::{admit, ActionPlan, ApprovalOutcome, RecordApprovalOp};

impl Home {
    /// Record one eligible principal's approval on the current root.
    /// Author separation applies when counting, including in readiness.
    pub fn record_action_approval(
        &self,
        branch: BranchId,
        approver: EntityId,
        plan: &ActionPlan,
        expected: [u8; 32],
    ) -> Result<ApprovalOutcome, Error> {
        let pass = admit::<RecordApprovalOp>(&self.shared.admission)?;
        let schema = self.schema();
        let mut outcome = None;
        self.moved(&pass, &[], |root, limits| {
            let at = self.now()?;
            limits.grant(root, Audience::new(approver, branch, at))?;
            let actor = Audience::new(approver, branch, at);
            let (key, vote) = plan.vote(root, schema, actor, expected)?;
            outcome = Some(vote);
            Ok(recorded(key, expected, at))
        })?;
        outcome.ok_or(Error::Poisoned)
    }
}
