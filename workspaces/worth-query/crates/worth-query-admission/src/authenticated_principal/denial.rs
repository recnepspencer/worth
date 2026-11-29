use super::WorthQueryRequestInterruption;

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum WorthQueryAuthenticationAdapterFailureKind {
    CredentialRejected,
    CredentialExpired,
    CredentialRevoked,
    BindingMismatch,
    DependencyUnavailable,
    Cancelled,
    DeadlineExceeded,
    ProtocolViolation,
    ClockUnavailable(worth_foundational::time::TimeUnavailable),
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct WorthQueryAuthenticationAdapterFailure {
    kind: WorthQueryAuthenticationAdapterFailureKind,
}

impl WorthQueryAuthenticationAdapterFailure {
    pub const fn new(kind: WorthQueryAuthenticationAdapterFailureKind) -> Self {
        Self { kind }
    }

    pub const fn kind(self) -> WorthQueryAuthenticationAdapterFailureKind {
        self.kind
    }
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum WorthQueryAuthenticationDenialKind {
    ForeignClock,
    AdapterFailed(WorthQueryAuthenticationAdapterFailureKind),
    AudienceMismatch,
    MethodMismatch,
    ValidationTimeInFuture,
    ClockUnavailable(worth_foundational::time::TimeUnavailable),
    Expired,
    Cancelled,
    DeadlineExceeded,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct WorthQueryAuthenticationDenial {
    kind: WorthQueryAuthenticationDenialKind,
}

impl WorthQueryAuthenticationDenial {
    pub(super) const fn new(kind: WorthQueryAuthenticationDenialKind) -> Self {
        Self { kind }
    }

    pub const fn kind(self) -> WorthQueryAuthenticationDenialKind {
        self.kind
    }

    pub(super) fn adapter_failed(failure: WorthQueryAuthenticationAdapterFailure) -> Self {
        Self::new(match failure.kind() {
            WorthQueryAuthenticationAdapterFailureKind::ClockUnavailable(cause) => {
                WorthQueryAuthenticationDenialKind::ClockUnavailable(cause)
            }
            kind => WorthQueryAuthenticationDenialKind::AdapterFailed(kind),
        })
    }

    pub(super) const fn interrupted(interruption: WorthQueryRequestInterruption) -> Self {
        let kind = match interruption {
            WorthQueryRequestInterruption::Cancelled => {
                WorthQueryAuthenticationDenialKind::Cancelled
            }
            WorthQueryRequestInterruption::DeadlineExceeded => {
                WorthQueryAuthenticationDenialKind::DeadlineExceeded
            }
        };
        Self { kind }
    }
}

crate::query_denial_report!(WorthQueryAuthenticationAdapterFailure, denial => {
    use crate::query_denial_description as describe;
    use WorthQueryAuthenticationAdapterFailureKind as Kind;
    match denial.kind {
        Kind::Cancelled => describe!("query.admission.authentication_adapter", Cancelled, "Authentication was cancelled."),
        Kind::DeadlineExceeded => describe!("query.admission.authentication_adapter", DeadlineElapsed, "The authentication deadline elapsed."),
        Kind::ClockUnavailable(_) | Kind::DependencyUnavailable =>
            describe!("query.admission.authentication_adapter", Unavailable, "An authentication dependency is unavailable."),
        Kind::ProtocolViolation => describe!("query.admission.authentication_adapter", Defect, "The authentication adapter violated its protocol."),
        Kind::CredentialRejected | Kind::CredentialExpired | Kind::CredentialRevoked | Kind::BindingMismatch =>
            describe!("query.admission.authentication_adapter", Authorization, "The authentication adapter rejected the credential."),
    }
});

impl std::error::Error for WorthQueryAuthenticationAdapterFailure {}

crate::query_denial_report!(WorthQueryAuthenticationDenial, denial => {
    use crate::query_denial_description as describe;
    use WorthQueryAuthenticationDenialKind as Kind;
    match denial.kind {
        Kind::AdapterFailed(kind) => describe!(
            "query.admission.authentication",
            from &WorthQueryAuthenticationAdapterFailure::new(kind),
            "The authentication adapter stopped.",
        ),
        Kind::Cancelled => describe!("query.admission.authentication", Cancelled, "Authentication was cancelled."),
        Kind::DeadlineExceeded => describe!("query.admission.authentication", DeadlineElapsed, "The authentication deadline elapsed."),
        Kind::ClockUnavailable(_) => describe!("query.admission.authentication", Unavailable, "The authentication clock is unavailable."),
        Kind::ForeignClock => describe!("query.admission.authentication", Conflict, "The authentication clock belongs to a different authority."),
        Kind::AudienceMismatch | Kind::MethodMismatch | Kind::ValidationTimeInFuture | Kind::Expired =>
            describe!("query.admission.authentication", Authorization, "The authentication evidence was refused."),
    }
});

impl std::error::Error for WorthQueryAuthenticationDenial {}
