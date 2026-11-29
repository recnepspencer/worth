//! A refused cold-open continuation retains the same original recovered claim.
use crate::recovery::WorldRecoveredUnpublishedEffects;

#[derive(Debug)]
pub enum WorldHomeTransitionUnopenedDenial {
    Admission(worth_proof::HomeProgramTransitionAdmissionDenial),
    OriginalOpenAlreadyDurable,
    Readmission(crate::durability::WorldReadmissionDenial),
    Open(super::WorldOpenAttemptRefusal),
}

#[derive(Debug)]
pub enum WorldHomeTransitionOpenResumeDenial {
    Admission(worth_proof::HomeProgramTransitionAdmissionDenial),
    Recovery(crate::recovery::RuntimeWorldRecoveryDenial),
    Source(super::NoEffectCause),
    Durable(crate::durability::WorldDurableMediumDenial),
    NotHomeBound,
    IdentityScope,
    NativeEffectAlreadyDurable,
    ReleaseInProgress,
}

#[derive(Debug)]
pub struct WorldHomeTransitionOpenResumeRefused {
    pub(crate) cause: WorldHomeTransitionOpenResumeDenial,
    pub(crate) custody: WorldRecoveredUnpublishedEffects,
}
impl WorldHomeTransitionOpenResumeRefused {
    pub fn reason(&self) -> &WorldHomeTransitionOpenResumeDenial {
        &self.cause
    }
    pub fn into_parts(
        self,
    ) -> (
        WorldHomeTransitionOpenResumeDenial,
        WorldRecoveredUnpublishedEffects,
    ) {
        (self.cause, self.custody)
    }
}

use worth_execution::report::Disposition::{CorrectInput, Final, Reauthorize, Retry};

crate::denial_report::world_denial_report!(WorldHomeTransitionUnopenedDenial, "home_transition_unopened", {
    Self::Admission(cause) => (
        "admission",
        "Admission refused the unopened World Home transition.",
        (with crate::denial_report::home_transition_admission(cause))
    ),
    Self::OriginalOpenAlreadyDurable => (
        "original_open_already_durable",
        "The original World Home transition is already durably open.",
        (Conflict, Final)
    ),
    Self::Readmission(cause) => (
        "readmission",
        "Readmission refused the unopened World Home transition.",
        (from cause)
    ),
    Self::Open(cause) => ("open", "The World Home transition could not be opened.", (from cause)),
});

use worth_execution::report::RetryHint::AfterBackoff;

crate::denial_report::world_denial_report!(WorldHomeTransitionOpenResumeDenial, "home_transition_open_resume", {
    Self::Admission(cause) => (
        "admission",
        "Admission refused resumption of the World Home transition open.",
        (with crate::denial_report::home_transition_admission(cause))
    ),
    Self::Recovery(cause) => (
        "recovery",
        "Recovery refused resumption of the World Home transition open.",
        (from cause)
    ),
    Self::Source(cause) => (
        "source",
        "The source refused resumption of the World Home transition open.",
        (from cause)
    ),
    Self::Durable(cause) => (
        "durable",
        "The durable medium refused resumption of the World Home transition open.",
        (from cause)
    ),
    Self::NotHomeBound => (
        "not_home_bound",
        "Resuming the World Home transition requires an attached Home.",
        (InvalidInput, CorrectInput)
    ),
    Self::IdentityScope => (
        "identity_scope",
        "The open identity is outside the World Home transition scope.",
        (Authorization, Reauthorize)
    ),
    Self::NativeEffectAlreadyDurable => (
        "native_effect_already_durable",
        "The Relational effect is already durable.",
        (Conflict, Final)
    ),
    Self::ReleaseInProgress => (
        "release_in_progress",
        "The World Home transition release is in progress.",
        (Conflict, Retry(AfterBackoff))
    ),
});

crate::denial_report::world_denial_report!(WorldHomeTransitionOpenResumeRefused, "home_transition_open_resume", {
    Self { cause, .. } => ("refused", "The World Home transition open could not resume.", (from cause)),
});
