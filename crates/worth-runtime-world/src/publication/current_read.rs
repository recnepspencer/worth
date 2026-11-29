//! Exact current control input for one original Relational publication.

/// A current-read requirement is a pre-effect condition, not write or Signal
/// authority. A performed Relational occurrence discharges it; settlement and
/// repair retain that original occurrence without requiring the head again.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum CurrentProductReadDependencyDenial {
    AlreadyRequired,
    UnsupportedComponentPlan,
    CurrentReadRequired,
    CutoverNotPerformed,
    CutoverDeadlineElapsed,
    Branch(crate::branch::RuntimeWorldBranchAdmissionDenial),
    WorldHeadUnavailable,
    Native(worth_relational::facade::mvcc::RelationalPublicationReadDependencyDenial),
    DurabilityUnsupported,
}

use worth_execution::report::Disposition::{CorrectInput, Final, Retry};
use worth_execution::report::RetryHint::AfterBasisAdvance;

crate::denial_report::world_denial_report!(CurrentProductReadDependencyDenial, "current_read_dependency", {
    Self::AlreadyRequired => (
        "already_required",
        "The publication already has a current product read dependency.",
        (InvalidInput, CorrectInput)
    ),
    Self::UnsupportedComponentPlan => (
        "unsupported_component_plan",
        "This component plan cannot carry a current product read dependency.",
        (InvalidInput, CorrectInput)
    ),
    Self::CurrentReadRequired => (
        "current_read_required",
        "This publication requires an admitted current product read.",
        (InvalidInput, CorrectInput)
    ),
    Self::CutoverNotPerformed => (
        "cutover_not_performed",
        "The current product read cutover did not perform.",
        (Conflict, Final)
    ),
    Self::CutoverDeadlineElapsed => (
        "cutover_deadline_elapsed",
        "The current product read cutover deadline elapsed.",
        (DeadlineElapsed, Final)
    ),
    Self::Branch(cause) => (
        "branch",
        "The World branch could not admit the current product read.",
        (from cause)
    ),
    Self::WorldHeadUnavailable => (
        "world_head_unavailable",
        "The selected World head is no longer available for the current read.",
        (Conflict, Retry(AfterBasisAdvance))
    ),
    Self::Native(cause) => (
        "native",
        "Relational refused the publication read dependency.",
        (with crate::denial_report::publication_read_dependency(cause)); cause
    ),
    Self::DurabilityUnsupported => (
        "durability_unsupported",
        "This durable publication cannot carry a current read dependency.",
        (InvalidInput, CorrectInput)
    ),
});
