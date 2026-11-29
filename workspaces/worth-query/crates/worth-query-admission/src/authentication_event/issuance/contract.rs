use std::future::Future;
use std::pin::Pin;

use crate::authenticated_principal::WorthQueryRequestScope;
use crate::authentication_event::intent::WorthQueryAuthenticationEventChallenge;

pub type WorthQueryAuthenticationEventFuture<'a> = Pin<
    Box<dyn Future<Output = Result<(), WorthQueryAuthenticationEventVerifierFailure>> + Send + 'a>,
>;

/// Installed host authentication checks the owner-issued challenge against a
/// real credential. A principal proof or caller boolean alone cannot issue it.
pub trait WorthQueryAuthenticationEventVerifier: Send + Sync + 'static {
    type Credential: Send + 'static;

    fn configuration_identity(&self) -> &str;

    fn verify<'a>(
        &'a self,
        credential: Self::Credential,
        challenge: &'a WorthQueryAuthenticationEventChallenge,
        scope: &'a WorthQueryRequestScope,
    ) -> WorthQueryAuthenticationEventFuture<'a>;
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum WorthQueryAuthenticationEventVerifierFailure {
    CredentialRejected,
    CredentialExpired,
    CredentialRevoked,
    DependencyUnavailable,
    ProtocolViolation,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum WorthQueryAuthenticationEventDenial {
    InvalidInstallation,
    WrongSchemaBinding,
    WrongOwner,
    PrincipalMismatch,
    IntentMismatch,
    PrincipalExpired,
    EventExpired,
    EventRevoked,
    EventUnavailable,
    MissingSigningProof,
    CapacityExceeded,
    EntropyUnavailable(getrandom::Error),
    IdentityExhausted,
    ClockRangeExceeded,
    ClockIdentityChanged,
    ClockRegressed,
    VerifierFailed(WorthQueryAuthenticationEventVerifierFailure),
    Cancelled,
    DeadlineExceeded,
}

crate::query_denial_report!(WorthQueryAuthenticationEventVerifierFailure, denial => {
    use crate::query_denial_description as description;
    match denial {
        Self::CredentialRejected => description!(
            "query.admission.authentication_event_verifier.credential_rejected",
            Authorization,
            "Authentication event verifier: credential rejected.",
        ),
        Self::CredentialExpired => description!(
            "query.admission.authentication_event_verifier.credential_expired",
            Authorization,
            "Authentication event verifier: credential expired.",
        ),
        Self::CredentialRevoked => description!(
            "query.admission.authentication_event_verifier.credential_revoked",
            Authorization,
            "Authentication event verifier: credential revoked.",
        ),
        Self::DependencyUnavailable => description!(
            "query.admission.authentication_event_verifier.dependency_unavailable",
            Unavailable,
            "Authentication event verifier: dependency unavailable.",
        ),
        Self::ProtocolViolation => description!(
            "query.admission.authentication_event_verifier.protocol_violation",
            Defect,
            "Authentication event verifier: protocol violation.",
        ),
    }
});

impl std::error::Error for WorthQueryAuthenticationEventVerifierFailure {}

crate::query_denial_report!(WorthQueryAuthenticationEventDenial, denial => {
    use crate::query_denial_description as description;
    match denial {
        Self::InvalidInstallation => description!(
            "query.admission.authentication_event.invalid_installation",
            InvalidInput,
            "Authentication event: invalid installation.",
        ),
        Self::WrongSchemaBinding => description!(
            "query.admission.authentication_event.wrong_schema_binding",
            Authorization,
            "Authentication event: wrong schema binding.",
        ),
        Self::WrongOwner => description!(
            "query.admission.authentication_event.wrong_owner",
            Authorization,
            "Authentication event: wrong owner.",
        ),
        Self::PrincipalMismatch => description!(
            "query.admission.authentication_event.principal_mismatch",
            Conflict,
            "Authentication event: principal mismatch.",
        ),
        Self::IntentMismatch => description!(
            "query.admission.authentication_event.intent_mismatch",
            Conflict,
            "Authentication event: intent mismatch.",
        ),
        Self::PrincipalExpired => description!(
            "query.admission.authentication_event.principal_expired",
            Authorization,
            "Authentication event: principal expired.",
        ),
        Self::EventExpired => description!(
            "query.admission.authentication_event.event_expired",
            Authorization,
            "Authentication event: event expired.",
        ),
        Self::EventRevoked => description!(
            "query.admission.authentication_event.event_revoked",
            Authorization,
            "Authentication event: event revoked.",
        ),
        Self::EventUnavailable => description!(
            "query.admission.authentication_event.event_unavailable",
            Unavailable,
            "Authentication event: event unavailable.",
        ),
        Self::MissingSigningProof => description!(
            "query.admission.authentication_event.missing_signing_proof",
            Authorization,
            "Authentication event: missing signing proof.",
        ),
        Self::CapacityExceeded => description!(
            "query.admission.authentication_event.capacity_exceeded",
            Exhausted,
            "Authentication event: capacity exceeded.",
        ),
        Self::EntropyUnavailable(_) => description!(
            "query.admission.authentication_event.entropy_unavailable",
            Unavailable,
            "Authentication event: entropy unavailable.",
        ),
        Self::IdentityExhausted => description!(
            "query.admission.authentication_event.identity_exhausted",
            Exhausted,
            "Authentication event: identity exhausted.",
        ),
        Self::ClockRangeExceeded => description!(
            "query.admission.authentication_event.clock_range_exceeded",
            Authorization,
            "Authentication event: clock range exceeded.",
        ),
        Self::ClockIdentityChanged => description!(
            "query.admission.authentication_event.clock_identity_changed",
            Conflict,
            "Authentication event: clock identity changed.",
        ),
        Self::ClockRegressed => description!(
            "query.admission.authentication_event.clock_regressed",
            Defect,
            "Authentication event: clock regressed.",
        ),
        Self::VerifierFailed(cause) => description!(
            "query.admission.authentication_event.verifier_failed",
            from cause,
            "Authentication event: verifier failed.",
        ),
        Self::Cancelled => description!(
            "query.admission.authentication_event.cancelled",
            Cancelled,
            "Authentication event: cancelled.",
        ),
        Self::DeadlineExceeded => description!(
            "query.admission.authentication_event.deadline_exceeded",
            DeadlineElapsed,
            "Authentication event: deadline exceeded.",
        ),
    }
});

impl std::error::Error for WorthQueryAuthenticationEventDenial {
    fn source(&self) -> Option<&(dyn std::error::Error + 'static)> {
        match self {
            Self::VerifierFailed(cause) => Some(cause),
            Self::EntropyUnavailable(cause) => Some(cause),
            Self::InvalidInstallation
            | Self::WrongSchemaBinding
            | Self::WrongOwner
            | Self::PrincipalMismatch
            | Self::IntentMismatch
            | Self::PrincipalExpired
            | Self::EventExpired
            | Self::EventRevoked
            | Self::EventUnavailable
            | Self::MissingSigningProof
            | Self::CapacityExceeded
            | Self::IdentityExhausted
            | Self::ClockRangeExceeded
            | Self::ClockIdentityChanged
            | Self::ClockRegressed
            | Self::Cancelled
            | Self::DeadlineExceeded => None,
        }
    }
}
