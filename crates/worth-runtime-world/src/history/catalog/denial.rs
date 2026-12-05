use crate::identity::{CompositeCommitIdentity, RuntimeWorldOwnerIdentity};
use worth_runtime_world_history_dag::facade::MergeParentsDenial;

/// The owner, retention, continuation or publication condition that stopped a
/// history operation. A changed inspection frontier requires a fresh page;
/// missing retained history must be handled as unavailable by the caller.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum CompositeHistoryCatalogDenial {
    InspectionRequest(worth_execution::WorkCeilingDenial),
    InspectionBackingUnavailable,
    Cancelled,
    DeadlineElapsed,
    ForeignOwner {
        expected: RuntimeWorldOwnerIdentity,
        actual: RuntimeWorldOwnerIdentity,
    },
    ForeignParent {
        expected: RuntimeWorldOwnerIdentity,
        actual: RuntimeWorldOwnerIdentity,
    },
    HistoryPinBasisMismatch,
    DuplicateCommit,
    RootAlreadyInstalled,
    MissingParent(CompositeCommitIdentity),
    CommitCapacityExhausted {
        maximum: usize,
    },
    ArithmeticOverflow,
    MetadataCapacityExhausted {
        maximum: usize,
        used: usize,
        requested: usize,
    },
    DependencyCountOverflow(CompositeCommitIdentity),
    ProtectionCountOverflow(CompositeCommitIdentity),
    UnknownProtectionTarget(CompositeCommitIdentity),
    ForeignInspectionCursor,
    InspectionFrontierChanged,
    NotPerformedPublication(CompositeCommitIdentity),
    ReservationMissing,
    ReservationCommitMismatch,
    ReservationParentMismatch,
    ReservationChargeMismatch,
    Merge(MergeParentsDenial),
}

use worth_execution::report::Disposition::*;
use worth_execution::report::RetryHint::AfterBasisAdvance;

crate::denial_report::world_denial_report!(CompositeHistoryCatalogDenial, "history", {
    Self::InspectionRequest(cause) => (
        "inspection_request",
        "The original execution request stopped World history inspection.",
        (from cause)
    ),
    Self::InspectionBackingUnavailable => (
        "inspection_backing_unavailable",
        "The World history inspection page could not allocate its backing.",
        (Exhausted, Final)
    ),
    Self::Cancelled => ("cancelled", "The history operation was cancelled.", (Cancelled, Final)),
    Self::DeadlineElapsed => (
        "deadline_elapsed",
        "The history operation deadline elapsed.",
        (DeadlineElapsed, Final)
    ),
    Self::ForeignOwner { .. } => (
        "foreign_owner",
        "The history subject belongs to another World.",
        (Authorization, Reauthorize)
    ),
    Self::ForeignParent { .. } => (
        "foreign_parent",
        "The history parent belongs to another World.",
        (Authorization, Reauthorize)
    ),
    Self::HistoryPinBasisMismatch => (
        "pin_basis_mismatch",
        "The history pin does not match the selected basis.",
        (RelationLaw, CorrectInput)
    ),
    Self::DuplicateCommit => (
        "duplicate_commit",
        "The composite commit is already installed.",
        (Conflict, Final)
    ),
    Self::RootAlreadyInstalled => (
        "root_already_installed",
        "The composite history root is already installed.",
        (Conflict, Final)
    ),
    Self::MissingParent(_) => (
        "missing_parent",
        "The requested history parent is unavailable.",
        (NotFound, Final)
    ),
    Self::CommitCapacityExhausted { .. } => (
        "commit_capacity_exhausted",
        "The World history commit capacity is exhausted.",
        (Exhausted, Final)
    ),
    Self::ArithmeticOverflow => (
        "arithmetic_overflow",
        "The World history counters cannot represent this operation.",
        (Exhausted, Escalate)
    ),
    Self::MetadataCapacityExhausted { .. } => (
        "metadata_capacity_exhausted",
        "The World history metadata capacity is exhausted.",
        (Exhausted, Final)
    ),
    Self::DependencyCountOverflow(_) => (
        "dependency_count_overflow",
        "The World cannot count another dependency on this commit.",
        (Exhausted, Escalate)
    ),
    Self::ProtectionCountOverflow(_) => (
        "protection_count_overflow",
        "The World cannot count another protection for this commit.",
        (Exhausted, Escalate)
    ),
    Self::UnknownProtectionTarget(_) => (
        "unknown_protection_target",
        "The requested publication is unavailable for protection.",
        (NotFound, Final)
    ),
    Self::ForeignInspectionCursor => (
        "foreign_inspection_cursor",
        "The inspection cursor belongs to another history.",
        (InvalidInput, CorrectInput)
    ),
    Self::InspectionFrontierChanged => (
        "inspection_frontier_changed",
        "The history frontier changed. Start a fresh inspection page.",
        (Conflict, Retry(AfterBasisAdvance))
    ),
    Self::NotPerformedPublication(_) => (
        "not_performed_publication",
        "The selected commit has no performed publication to protect.",
        (InvalidInput, CorrectInput)
    ),
    Self::ReservationMissing => (
        "reservation_missing",
        "The history reservation is missing.",
        (Defect, Escalate)
    ),
    Self::ReservationCommitMismatch => (
        "reservation_commit_mismatch",
        "The history reservation does not match its commit.",
        (Defect, Escalate)
    ),
    Self::ReservationParentMismatch => (
        "reservation_parent_mismatch",
        "The history reservation does not match its parent.",
        (Defect, Escalate)
    ),
    Self::ReservationChargeMismatch => (
        "reservation_charge_mismatch",
        "The history reservation does not match its charge.",
        (Defect, Escalate)
    ),
    Self::Merge(cause) => (
        "merge",
        "The two commits cannot be merged.",
        (with crate::denial_report::merge_parents_posture(cause)); cause
    ),
});
