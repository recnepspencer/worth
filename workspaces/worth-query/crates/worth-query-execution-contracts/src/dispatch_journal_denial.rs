//! Durable recovery claim and dispatch-journal denial vocabulary.

use worth_foundational::facade::{
    CorrectionMaterialPinIdentity, DurableCompositeCommitIdentity,
    DurableCompositePublicationAttemptIdentity, DurableRecoveryClaimIdentity,
    RecoveryClaimDisposition,
};

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct QueryRecoveryClaim {
    pub original: DurableCompositeCommitIdentity,
    pub attempt: DurableCompositePublicationAttemptIdentity,
    pub branch_ordinal: Option<u64>,
    pub expires_at_unix_ms: u64,
    pub material_pin: CorrectionMaterialPinIdentity,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum QueryRecoveryRecord {
    Claim(QueryRecoveryClaim),
    Disposition {
        claim: DurableRecoveryClaimIdentity,
        terminal: RecoveryClaimDisposition,
    },
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct QueryRecordedRecoveryClaim {
    pub identity: DurableRecoveryClaimIdentity,
    pub claim: QueryRecoveryClaim,
    pub terminal: Option<RecoveryClaimDisposition>,
}

#[derive(Clone, Debug, Eq, PartialEq)]
pub enum QueryDispatchJournalDenial {
    UnsupportedVersion(u32),
    MalformedFrame,
    Checksum,
    ForeignHome,
    PrefixMismatch,
    IdentityExhausted,
    AttemptIdentityMismatch,
    /// The same effect already has an attempt awaiting its observation.
    AttemptAwaitingObservation,
    /// A completed external effect is never contacted again.
    EffectAlreadyCompleted,
    UnknownAttempt,
    AttemptAlreadyObserved,
    /// This runtime has no durable Home journal; its custody is process-local.
    JournalUnavailable,
    OwnerUnavailable,
    StaleIncarnation,
    PublicationPending,
    PublicationNoEffect,
    PublicationGenerationMismatch,
    PublicationUnresolved,
    Storage(String),
    Execution(worth_execution::WorkCeilingDenial),
}

worth_query_admission::query_denial_report!(QueryDispatchJournalDenial, denial => {
    use worth_query_admission::query_denial_description as description;
    match denial {
        Self::UnsupportedVersion(..) => description!(
            "query.contracts.dispatch_journal.unsupported_version",
            InvalidInput,
            "Dispatch journal: unsupported version.",
        ),
        Self::MalformedFrame => description!(
            "query.contracts.dispatch_journal.malformed_frame",
            InvalidInput,
            "Dispatch journal: malformed frame.",
        ),
        Self::Checksum => description!(
            "query.contracts.dispatch_journal.checksum",
            InvalidInput,
            "Dispatch journal: checksum.",
        ),
        Self::ForeignHome => description!(
            "query.contracts.dispatch_journal.foreign_home",
            Conflict,
            "Dispatch journal: foreign home.",
        ),
        Self::PrefixMismatch => description!(
            "query.contracts.dispatch_journal.prefix_mismatch",
            Conflict,
            "Dispatch journal: prefix mismatch.",
        ),
        Self::IdentityExhausted => description!(
            "query.contracts.dispatch_journal.identity_exhausted",
            Exhausted,
            "Dispatch journal: identity exhausted.",
        ),
        Self::AttemptIdentityMismatch => description!(
            "query.contracts.dispatch_journal.attempt_identity_mismatch",
            Conflict,
            "Dispatch journal: attempt identity mismatch.",
        ),
        Self::AttemptAwaitingObservation => description!(
            "query.contracts.dispatch_journal.attempt_awaiting_observation",
            InvalidInput,
            "Dispatch journal: attempt awaiting observation.",
        ),
        Self::EffectAlreadyCompleted => description!(
            "query.contracts.dispatch_journal.effect_already_completed",
            Conflict,
            "Dispatch journal: effect already completed.",
        ),
        Self::UnknownAttempt => description!(
            "query.contracts.dispatch_journal.unknown_attempt",
            NotFound,
            "Dispatch journal: unknown attempt.",
        ),
        Self::AttemptAlreadyObserved => description!(
            "query.contracts.dispatch_journal.attempt_already_observed",
            Conflict,
            "Dispatch journal: attempt already observed.",
        ),
        Self::JournalUnavailable => description!(
            "query.contracts.dispatch_journal.journal_unavailable",
            Unavailable,
            "Dispatch journal: journal unavailable.",
        ),
        Self::OwnerUnavailable => description!(
            "query.contracts.dispatch_journal.owner_unavailable",
            Unavailable,
            "Dispatch journal: owner unavailable.",
        ),
        Self::StaleIncarnation => description!(
            "query.contracts.dispatch_journal.stale_incarnation",
            Conflict,
            "Dispatch journal: stale incarnation.",
        ),
        Self::PublicationPending => description!(
            "query.contracts.dispatch_journal.publication_pending",
            Conflict,
            "Dispatch journal: publication pending.",
        ),
        Self::PublicationNoEffect => description!(
            "query.contracts.dispatch_journal.publication_no_effect",
            InvalidInput,
            "Dispatch journal: publication no effect.",
        ),
        Self::PublicationGenerationMismatch => description!(
            "query.contracts.dispatch_journal.publication_generation_mismatch",
            Conflict,
            "Dispatch journal: publication generation mismatch.",
        ),
        Self::PublicationUnresolved => description!(
            "query.contracts.dispatch_journal.publication_unresolved",
            Indeterminate,
            "Dispatch journal: publication unresolved.",
        ),
        Self::Storage(..) => description!(
            "query.contracts.dispatch_journal.storage",
            Unavailable,
            "Dispatch journal: storage.",
        ),
        Self::Execution(cause) => description!(
            "query.contracts.dispatch_journal.execution",
            from cause,
            "Dispatch journal: execution.",
        ),
    }
});

impl std::error::Error for QueryDispatchJournalDenial {
    fn source(&self) -> Option<&(dyn std::error::Error + 'static)> {
        match self {
            Self::Execution(cause) => Some(cause),
            Self::UnsupportedVersion(..)
            | Self::MalformedFrame
            | Self::Checksum
            | Self::ForeignHome
            | Self::PrefixMismatch
            | Self::IdentityExhausted
            | Self::AttemptIdentityMismatch
            | Self::AttemptAwaitingObservation
            | Self::EffectAlreadyCompleted
            | Self::UnknownAttempt
            | Self::AttemptAlreadyObserved
            | Self::JournalUnavailable
            | Self::OwnerUnavailable
            | Self::StaleIncarnation
            | Self::PublicationPending
            | Self::PublicationNoEffect
            | Self::PublicationGenerationMismatch
            | Self::PublicationUnresolved
            | Self::Storage(..) => None,
        }
    }
}
