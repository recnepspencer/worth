//! Why a reference's policy could not be read, decided or changed.
use super::{
    BranchProtectionDenial, ProductBranchReferenceCellDenial, RuntimeWorldBranchAdmissionDenial,
};
use crate::durability::WorldDurableMediumDenial;
use crate::retention::frontier_pin::RetentionPortDenial;
use worth_execution::report::Disposition::{Escalate, Final, Retry};
use worth_execution::report::RetryHint::{AfterBackoff, AfterBasisAdvance, WithFreshAuthority};
use worth_execution::{ExecutionStop, WorkCeilingDenial};

#[derive(Debug)]
pub enum RuntimeWorldReferenceDenial {
    OwnerUnavailable,
    BranchUnavailable,
    /// The reference moved after it was observed.
    HeadMoved,
    /// The reference is already a tag.
    TagAlreadyExists,
    /// Only a reference named as a tag can become one.
    NotTagName,
    Busy,
    /// An earlier change's fate is decided on reopening.
    ReopenRequired,
    Protection(BranchProtectionDenial),
    Branch(RuntimeWorldBranchAdmissionDenial),
    Retention(RetentionPortDenial),
    Request(WorkCeilingDenial),
    /// The request stopped after the change was submitted.
    PendingRequest(ExecutionStop),
    Durable(WorldDurableMediumDenial),
}

impl From<ProductBranchReferenceCellDenial> for RuntimeWorldReferenceDenial {
    fn from(denial: ProductBranchReferenceCellDenial) -> Self {
        use ProductBranchReferenceCellDenial as Cell;
        match denial {
            Cell::Protection(denial) => Self::Protection(denial),
            Cell::MovementInFlight => Self::Busy,
            Cell::RecoveryRequired => Self::ReopenRequired,
            Cell::ExpectedHeadMismatch(_) => Self::HeadMoved,
            _ => Self::BranchUnavailable,
        }
    }
}

crate::denial_report::world_denial_report!(RuntimeWorldReferenceDenial, "reference", {
    Self::OwnerUnavailable => ("owner_unavailable", "The World owner is unavailable.", (Unavailable, Retry(WithFreshAuthority))),
    Self::BranchUnavailable => ("branch_unavailable", "The branch is unavailable.", (NotFound, Final)),
    Self::HeadMoved => ("head_moved", "The branch moved after it was observed.", (Conflict, Retry(AfterBasisAdvance))),
    Self::TagAlreadyExists => ("tag_already_exists", "The tag already exists and is immutable.", (Conflict, Final)),
    Self::NotTagName => ("not_tag_name", "Only a reference named as a tag can become one.", (InvalidInput, Final)),
    Self::Busy => ("busy", "Another change of the branch is in progress.", (Conflict, Retry(AfterBackoff))),
    Self::ReopenRequired => ("reopen_required", "Reopen the Home to settle an earlier change of the branch.", (Indeterminate, Escalate)),
    Self::Protection(cause) => ("protection", "The branch's protection refused.", (from cause)),
    Self::Branch(cause) => ("branch", "The branch could not be admitted.", (from cause)),
    Self::Retention(cause) => ("retention", "The Home could not retain the frontier.", (from cause)),
    Self::Request(cause) => ("request", "Execution stopped the branch change.", (from cause)),
    Self::PendingRequest(cause) => ("pending_request", "Reopen the Home to settle the submitted branch change.", (Indeterminate, Escalate); cause),
    Self::Durable(cause) => ("durable", "The durable World refused the branch change.", (from cause)),
});
