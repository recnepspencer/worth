//! A merge approval: minted only by the approving principal's own session
//! and recorded in the home, where it counts toward the target policy's
//! quorums for exactly the plan it names.

use worth_authz::Ability;
use worth_id::{BranchId, EntityId};
use worth_merge::MergePlanDigest;
use worth_relational::Resolutions;

use super::branches::SessionBranches;
use crate::Error;

/// One principal's approval of one merge plan, minted by its own session:
/// a merge presents it, and cannot claim an approver otherwise.
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct MergeApproval {
    pub(super) target: BranchId,
    pub(super) source: BranchId,
    pub(super) digest: MergePlanDigest,
    pub(super) approver: EntityId,
}

impl MergeApproval {
    pub fn approver(&self) -> EntityId {
        self.approver
    }

    pub fn digest(&self) -> MergePlanDigest {
        self.digest
    }
}

impl<P> SessionBranches<'_, P> {
    /// Approves merging `source` into `target` under the plan `digest`
    /// with no resolutions, as the session's principal; see
    /// [`Self::approve_plan`].
    pub fn approve(
        &self,
        target: BranchId,
        source: BranchId,
        digest: MergePlanDigest,
    ) -> Result<MergeApproval, Error> {
        self.approve_plan((target, source), &Resolutions::new(), digest)
    }

    /// Approves merging `source` into `target` by the plan `resolutions`
    /// make, which must still digest to `digest`, as the session's
    /// principal. The approval is recorded in the home, where no rewind
    /// takes it back, and counts toward the target policy's quorums for
    /// exactly this plan; it is refused unless the principal may approve
    /// on the target and read every row the merge touches.
    pub fn approve_plan(
        &self,
        (target, source): (BranchId, BranchId),
        resolutions: &Resolutions,
        digest: MergePlanDigest,
    ) -> Result<MergeApproval, Error> {
        self.require(target, Ability::Approve)?;
        self.require(source, Ability::Enter)?;
        let principal = self.session.principal();
        let plan = (resolutions, digest);
        self.core()
            .rel
            .record_approval((target, source), principal, plan)?;
        Ok(MergeApproval {
            target,
            source,
            digest,
            approver: self.session.principal(),
        })
    }
}
