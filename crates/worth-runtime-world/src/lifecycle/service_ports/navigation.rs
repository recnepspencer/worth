//! Why a personal workspace reference did not take one undo or redo step.
#[derive(Debug)]
pub enum ProductBranchNavigationDenial {
    OwnerUnavailable,
    /// Another change of the reference is in progress.
    Busy,
    /// The expected head is no longer the reference's head.
    HeadMoved,
    /// The target is not another commit on the head's first-parent line, or
    /// is observed on another reference.
    NotOnFirstParentLine,
    /// The Home's journal refused the step's record; nothing moved.
    Journal(crate::durability::WorldDurableMediumDenial),
    /// The reference's protection refused: it is protected, shared or a tag.
    Protection(crate::branch::BranchProtectionDenial),
    Branch(crate::branch::RuntimeWorldBranchAdmissionDenial),
    Relational(worth_relational::facade::branch::RelationalBranchNavigationDenial),
    Signal,
    /// The component heads no longer correspond.
    Correspondence,
    /// Head retention or history protection could not be issued.
    Retention,
    /// The installed cross-branch admission refused the step; nothing moved.
    CrossBranch(crate::head_move::WorldHeadMoveRefusal),
    /// The step's record or a moved component may disagree with the
    /// reference. The reference refuses every move until the Home reopens,
    /// which completes the step.
    RecoveryRequired,
}

use worth_execution::report::Disposition::{CorrectInput, Escalate, Final, Retry};
use worth_execution::report::RetryHint::{AfterBackoff, AfterBasisAdvance, WithFreshAuthority};

crate::denial_report::world_denial_report!(ProductBranchNavigationDenial, "branch_navigation", {
    Self::OwnerUnavailable => (
        "owner_unavailable",
        "The World branch owner is unavailable.",
        (Unavailable, Retry(WithFreshAuthority))
    ),
    Self::HeadMoved => (
        "head_moved",
        "The branch head moved before the step.",
        (Conflict, Retry(AfterBasisAdvance))
    ),
    Self::NotOnFirstParentLine => (
        "not_on_first_parent_line",
        "The target is not on the branch head's first-parent line.",
        (InvalidInput, CorrectInput)
    ),
    Self::Busy => (
        "busy",
        "Another change of the branch is in progress.",
        (Conflict, Retry(AfterBackoff))
    ),
    Self::Journal(cause) => (
        "journal",
        "The durable World refused to record the step.",
        (from cause)
    ),
    Self::Protection(cause) => (
        "protection",
        "The branch's protection refused the step.",
        (from cause)
    ),
    Self::Branch(cause) => (
        "branch",
        "Branch admission refused the step.",
        (from cause)
    ),
    Self::Relational(_) => (
        "relational",
        "The Relational owner refused to move its branch head.",
        (Conflict, Retry(AfterBackoff))
    ),
    Self::Signal => (
        "signal",
        "The Signal owner could not select the retained workspace point.",
        (Conflict, Retry(AfterBasisAdvance))
    ),
    Self::Correspondence => (
        "correspondence",
        "The component heads no longer correspond.",
        (Conflict, Retry(AfterBasisAdvance))
    ),
    Self::Retention => (
        "retention",
        "The moved head's retention could not be issued.",
        (Unavailable, Retry(AfterBackoff))
    ),
    Self::CrossBranch(_) => (
        "cross_branch",
        "The installed cross-branch admission refused the step.",
        (Invariant, Final)
    ),
    Self::RecoveryRequired => (
        "recovery_required",
        "The step is not settled; reopen the Home to complete it.",
        (Indeterminate, Escalate)
    ),
});
