//! Why a personal workspace reference did not take one undo or redo step.
#[derive(Debug)]
pub enum ProductBranchNavigationDenial {
    OwnerUnavailable,
    /// The expected head is no longer the reference's head.
    HeadMoved,
    /// The target is not another commit on the head's first-parent line, or
    /// is observed on another reference.
    NotOnFirstParentLine,
    /// A commit between the head and the target changed the Signal component.
    /// Signal retains no historical heads to return to.
    SignalComponentChanged,
    /// The Home journals its references; journaled navigation is not yet
    /// supported, so nothing was moved.
    DurableHomeUnsupported,
    /// The reference's protection refused: it is protected, shared or a tag.
    Protection(crate::branch::BranchProtectionDenial),
    Branch(crate::branch::RuntimeWorldBranchAdmissionDenial),
    Relational(worth_relational::facade::branch::RelationalBranchNavigationDenial),
    /// The component heads no longer correspond.
    Correspondence,
    /// Head retention or history protection could not be issued.
    Retention,
    /// A component moved but the reference did not, and the component could
    /// not be returned. The Home must recover before serving this reference.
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
    Self::SignalComponentChanged => (
        "signal_component_changed",
        "A commit in the step changed reactive Signal state, which cannot be stepped over.",
        (Conflict, Final)
    ),
    Self::DurableHomeUnsupported => (
        "durable_home_unsupported",
        "Navigation is not yet journaled on a durable Home.",
        (Unavailable, Final)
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
    Self::RecoveryRequired => (
        "recovery_required",
        "A component moved without the reference; recover the Home before proceeding.",
        (Indeterminate, Escalate)
    ),
});
