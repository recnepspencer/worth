//! Why a World product root was not replaced.
#[derive(Debug)]
pub enum ProductRootAdoptionDenial {
    OwnerUnavailable,
    Busy,
    RootReplaced,
    HeadMoved,
    CandidateSourceMismatch,
    Stopped(worth_execution::MapKernelStop),
    Branch(crate::branch::RuntimeWorldBranchAdmissionDenial),
    Durable(crate::durability::WorldDurableMediumDenial),
    Ancestry(crate::history::CompositeMergeBaseDenial),
    /// The root's protection refused, or the candidate is a tag.
    Protection(crate::branch::BranchProtectionDenial),
    RecoveryRequired,
}

use worth_execution::report::Disposition::{CorrectInput, Escalate, Retry};
use worth_execution::report::RetryHint::{AfterBackoff, AfterBasisAdvance, WithFreshAuthority};

crate::denial_report::world_denial_report!(ProductRootAdoptionDenial, "root_adoption", {
    Self::OwnerUnavailable => (
        "owner_unavailable",
        "The World product root owner is unavailable.",
        (Unavailable, Retry(WithFreshAuthority))
    ),
    Self::Busy => ("busy", "The World product root is busy.", (Conflict, Retry(AfterBackoff))),
    Self::RootReplaced => (
        "root_replaced",
        "The World product root has been replaced.",
        (Conflict, Retry(WithFreshAuthority))
    ),
    Self::HeadMoved => (
        "head_moved",
        "The World product root head moved.",
        (Conflict, Retry(AfterBasisAdvance))
    ),
    Self::CandidateSourceMismatch => (
        "candidate_source_mismatch",
        "The root adoption candidate does not match the selected source.",
        (InvalidInput, CorrectInput)
    ),
    Self::Stopped(cause) => (
        "stopped",
        "Execution stopped World product root adoption.",
        (with crate::denial_report::kernel_stop_posture(*cause)); cause
    ),
    Self::Branch(cause) => (
        "branch",
        "Branch admission refused World product root adoption.",
        (from cause)
    ),
    Self::Durable(cause) => (
        "durable",
        "The durable medium refused World product root adoption.",
        (from cause)
    ),
    Self::Ancestry(cause) => (
        "ancestry",
        "The candidate's ancestry could not be established.",
        (from cause)
    ),
    Self::Protection(cause) => (
        "protection",
        "The branch's protection refused the adoption.",
        (from cause)
    ),
    Self::RecoveryRequired => (
        "recovery_required",
        "Recover the previous World product root adoption before proceeding.",
        (Indeterminate, Escalate)
    ),
});
