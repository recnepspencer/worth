//! Original-effect continuation never returns a fabricated live Performed value.
use crate::{history::WorldReadmittedPublication, recovery::WorldRecoveredUnpublishedEffects};
mod control;
mod progress;
mod retention;
pub(crate) use control::HomeTransitionEffectControlState;
pub use control::{WorldHomeTransitionEffectControlForTest, WorldHomeTransitionEffectInterruption};
pub use progress::WorldHomeTransitionEffectProgress;

#[derive(Debug)]
pub enum WorldHomeTransitionEffectDenial {
    Admission(worth_proof::HomeProgramTransitionAdmissionDenial),
    Plan(worth_foundational::facade::HomeProgramTransitionDescriptionDenial),
    Source(crate::publication::NoEffectCause),
    Recovery(crate::recovery::RuntimeWorldRecoveryDenial),
    Medium(crate::durability::WorldDurableMediumDenial),
    Readmission(crate::durability::WorldReadmissionDenial),
    History(crate::history::CompositeHistoryCatalogDenial),
    NativeEffectRequired,
    SignalContinuation(crate::recovery::WorldRecoveredContinuationDenial),
    IdentityScope,
    NativeEffectMismatch,
    ReleaseInProgress,
    RetentionCapacity,
    RetentionScope,
    NativeRetention(worth_relational::facade::branch::RelationalBranchBasisDenial),
    SignalRetention(worth_signal::facade::branch::SignalBranchRetentionAcquisitionDenial),
    RetentionOwnerFailure,
    WorldHeadUnavailable,
}

#[derive(Debug)]
pub enum WorldHomeTransitionEffectOutcome {
    Continued(WorldReadmittedPublication),
    /// The same owner has more work to advance. This includes an acknowledged
    /// occurrence awaiting materialization; it is not an unknown-fate proof.
    Pending(WorldRecoveredUnpublishedEffects),
    EvidenceRequired(WorldRecoveredUnpublishedEffects),
    Indeterminate(WorldRecoveredUnpublishedEffects),
    ReopenRequired(WorldRecoveredUnpublishedEffects),
    Refused {
        cause: WorldHomeTransitionEffectDenial,
        custody: WorldRecoveredUnpublishedEffects,
    },
}

use worth_execution::report::Disposition::{CorrectInput, Escalate, Final, Reauthorize, Retry};
use worth_execution::report::RetryHint::AfterBackoff;

use worth_foundational::facade::HomeProgramTransitionDescriptionDenial;

crate::denial_report::world_denial_report!(WorldHomeTransitionEffectDenial, "home_transition_effect", {
    Self::Admission(cause) => (
        "admission",
        "Admission refused the World Home transition effect.",
        (with crate::denial_report::home_transition_admission(cause))
    ),
    Self::Plan(HomeProgramTransitionDescriptionDenial::ForeignHome | HomeProgramTransitionDescriptionDenial::ForeignBranch) => (
        "plan",
        "The Home program transition description is invalid.",
        (Authorization, Reauthorize)
    ),
    Self::Plan(HomeProgramTransitionDescriptionDenial::StepOutOfRange) => (
        "plan",
        "The Home program transition description is invalid.",
        (InvalidInput, CorrectInput)
    ),
    Self::Source(cause) => ("source", "The source refused the World Home transition effect.", (from cause)),
    Self::Recovery(cause) => (
        "recovery",
        "Recovery refused the World Home transition effect.",
        (from cause)
    ),
    Self::Medium(cause) => (
        "medium",
        "The durable medium refused the World Home transition effect.",
        (from cause)
    ),
    Self::Readmission(cause) => (
        "readmission",
        "Readmission refused the World Home transition effect.",
        (from cause)
    ),
    Self::History(cause) => ("history", "World history refused the Home transition effect.", (from cause)),
    Self::NativeEffectRequired => (
        "native_effect_required",
        "The Relational effect must be established before the World transition effect.",
        (Conflict, Final)
    ),
    Self::SignalContinuation(cause) => (
        "signal_continuation",
        "The original Signal leg could not be completed.",
        (from cause)
    ),
    Self::IdentityScope => (
        "identity_scope",
        "The identity is outside the World transition scope.",
        (Authorization, Reauthorize)
    ),
    Self::NativeEffectMismatch => (
        "native_effect_mismatch",
        "The Relational effect disagrees with the World Home transition.",
        (Invariant, Escalate)
    ),
    Self::ReleaseInProgress => (
        "release_in_progress",
        "Release of the World Home transition effect is in progress.",
        (Conflict, Retry(AfterBackoff))
    ),
    Self::RetentionCapacity => (
        "retention_capacity",
        "No retention capacity is available for the World Home transition.",
        (Exhausted, Retry(AfterBackoff))
    ),
    Self::RetentionScope => (
        "retention_scope",
        "The retention proof is outside the World Home transition scope.",
        (Authorization, Reauthorize)
    ),
    Self::NativeRetention(cause) => (
        "native_retention",
        "Relational refused retention of the World Home transition effect.",
        (from cause)
    ),
    Self::SignalRetention(cause) => (
        "signal_retention",
        "Signal refused retention of the World Home transition effect.",
        (via crate::denial_report::signal_retention(cause))
    ),
    Self::RetentionOwnerFailure => (
        "retention_owner_failure",
        "A retention owner failed while securing the World Home transition effect.",
        (Defect, Escalate)
    ),
    Self::WorldHeadUnavailable => (
        "world_head_unavailable",
        "The required World head is unavailable for the Home transition effect.",
        (Unavailable, Final)
    ),
});
