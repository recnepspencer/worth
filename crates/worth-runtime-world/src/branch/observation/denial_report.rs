use super::RuntimeWorldBranchAdmissionDenial;
use worth_execution::report::Disposition::*;
use worth_execution::report::RetryHint::WithFreshAuthority;

crate::denial_report::world_denial_report!(RuntimeWorldBranchAdmissionDenial, "branch_admission", {
    Self::HomeCreationRequestRequired => (
        "home_creation_request_required",
        "Use a Home branch creation request.",
        (InvalidInput, CorrectInput)
    ),
    Self::MemoryCreationRequestRequired => (
        "memory_creation_request_required",
        "Use a memory branch creation request.",
        (InvalidInput, CorrectInput)
    ),
    Self::ProgramSourceRequired => (
        "program_source_required",
        "Branch creation requires an admitted program source.",
        (InvalidInput, CorrectInput)
    ),
    Self::ForeignProgramSource => (
        "foreign_program_source",
        "The program source belongs to another owner.",
        (Authorization, Reauthorize)
    ),
    Self::ProgramSourceMismatch => (
        "program_source_mismatch",
        "The program source does not match the selected basis.",
        (Conflict, CorrectInput)
    ),
    Self::CancelledBeforeEffect => (
        "cancelled_before_effect",
        "Branch admission was cancelled before effects.",
        (Cancelled, Final)
    ),
    Self::DeadlineBeforeEffect => (
        "deadline_before_effect",
        "The branch admission deadline elapsed before effects.",
        (DeadlineElapsed, Final)
    ),
    Self::OwnerUnavailable => (
        "owner_unavailable",
        "The World owner is unavailable.",
        (Unavailable, Retry(WithFreshAuthority))
    ),
    Self::ForeignOwner => (
        "foreign_owner",
        "The branch selection belongs to another World owner.",
        (Authorization, Reauthorize)
    ),
    Self::StaleIncarnation => (
        "stale_incarnation",
        "The branch selection belongs to a stale incarnation.",
        (Conflict, Retry(WithFreshAuthority))
    ),
    Self::RetiredBranch => ("retired_branch", "The product branch is retired.", (NotFound, Final)),
    Self::DuplicateName => (
        "duplicate_name",
        "The product branch name is already in use.",
        (Conflict, CorrectInput)
    ),
    Self::CapacityExhausted => (
        "capacity_exhausted",
        "The World branch capacity is exhausted.",
        (Exhausted, Final)
    ),
    Self::IdentityExhausted => (
        "identity_exhausted",
        "The World cannot issue another branch identity.",
        (Exhausted, Escalate)
    ),
    Self::PlansOmitted => (
        "plans_omitted",
        "Branch creation requires explicit plans for both components.",
        (InvalidInput, CorrectInput)
    ),
    Self::UnsupportedRetainedSourcePlan => (
        "unsupported_retained_source_plan",
        "Retained branch creation requires fork destinations for both components.",
        (InvalidInput, CorrectInput)
    ),
    Self::CustodyCapacityExhausted => (
        "custody_capacity_exhausted",
        "The World has no space for another component custody record.",
        (Exhausted, Final)
    ),
    Self::StaleSourceHead => (
        "stale_source_head",
        "The source branch head changed after observation.",
        (Conflict, Retry(WithFreshAuthority))
    ),
    Self::ForkSourceChanged => (
        "fork_source_changed",
        "The component fork source no longer matches the admitted basis.",
        (Conflict, Retry(WithFreshAuthority))
    ),
    Self::EmptyNativeForkSource => (
        "empty_native_fork_source",
        "Native requires a published, nonempty fork source.",
        (InvalidInput, CorrectInput)
    ),
    Self::HistoryEntryUnavailable => (
        "history_entry_unavailable",
        "The selected history entry is unavailable.",
        (Unavailable, Final)
    ),
    Self::CrossBranchRefused => (
        "cross_branch_refused",
        "The installed cross-branch admission refused the new branch.",
        (Invariant, Final)
    ),
});

use super::ProductBranchObservationMismatch;

crate::denial_report::world_denial_report!(ProductBranchObservationMismatch, "branch_observation", {
    Self { .. } => (
        "mismatch", "The product branch observations differ.",
        (Conflict, Final)
    ),
});
