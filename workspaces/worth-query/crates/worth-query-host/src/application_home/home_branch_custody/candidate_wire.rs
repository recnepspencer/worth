//! The same candidate fields are recorded in the journal and checkpoint.
use super::wire::{Frame, Input};
use super::{HomeBranchCustodyDenial, HomeReviewCandidate};
use worth_runtime_world::facade::PinId;

impl HomeReviewCandidate {
    pub(super) fn emit(self, out: &mut Frame<'_>) {
        out.u64(self.review_branch);
        out.u64(self.review_branch_head);
        out.u64(self.branch_revision);
        out.u64(self.frontier_pin.ordinal());
    }

    pub(super) fn decode(input: &mut Input<'_>) -> Result<Self, HomeBranchCustodyDenial> {
        Ok(Self {
            review_branch: input.u64()?,
            review_branch_head: input.u64()?,
            branch_revision: input.u64()?,
            frontier_pin: PinId::from_retention_owner(input.u64()?),
        })
    }
}
