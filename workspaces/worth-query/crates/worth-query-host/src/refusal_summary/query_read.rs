//! Read-path refusals classified by their own kind, never by the outer wrapper.
use worth_query_execution::facade::primary_graph::{
    WorthQueryApplicationContinuationDenial, WorthQueryApplicationContinuationDenialKind as Page,
    WorthQueryApplicationOneShotDenial, WorthQueryApplicationOneShotDenialKind as Read,
    WorthQueryApplicationQueryAdmissionDenial,
    WorthQueryApplicationQueryAdmissionDenialKind as Admit, WorthQueryEntityResolutionDenial,
    WorthQueryEntityResolutionDenialKind as Resolve,
    WorthQueryEntityResolutionRefusalKind as Refused,
};

#[cfg(feature = "persistent-naming")]
use crate::session::SessionNamingReadDenial;

use super::request::{
    AMBIGUOUS_KEY, BAD_INPUT, BUSY, CAPACITY, INTERNAL, MISSING_ITEM, PERMISSION, STALE, STORAGE,
};
use super::stops::{authorization, content, native, projection, session};
use super::summary::{WorthQueryRefusalSummary as Summary, WorthQueryUserFacingRefusal};

impl WorthQueryUserFacingRefusal for WorthQueryApplicationOneShotDenial {
    fn user_summary(&self) -> Summary {
        match self.kind() {
            Read::StalePrincipal => PERMISSION,
            Read::Authorization(kind) => authorization(&kind),
            Read::Projection(kind) => projection(&kind),
            Read::ExecutionRequest(kind) => session(&kind),
            Read::StaleScope => MISSING_ITEM,
            Read::Content(cause) => content(&cause),
            Read::SourceObservationAllocation { .. } => CAPACITY,
            Read::ForeignPlan => INTERNAL,
            _ => return Summary::from_denial(self),
        }
        .with_report(self)
    }
}

impl WorthQueryUserFacingRefusal for WorthQueryApplicationContinuationDenial {
    fn user_summary(&self) -> Summary {
        match self.kind() {
            Page::StalePrincipal => PERMISSION,
            Page::Authorization(kind) => authorization(&kind),
            Page::Projection(kind) => projection(&kind),
            Page::ExecutionRequest(kind) => session(&kind),
            Page::StaleScope => MISSING_ITEM,
            Page::ContinuationBoundaryRejected => STALE,
            Page::Content(cause) => content(&cause),
            Page::ForeignPlan | Page::ContinuationPageWidthInvalid => INTERNAL,
            _ => return Summary::from_denial(self),
        }
        .with_report(self)
    }
}

impl WorthQueryUserFacingRefusal for WorthQueryApplicationQueryAdmissionDenial {
    fn user_summary(&self) -> Summary {
        admission(&self.kind()).with_report(self)
    }
}

pub(super) fn admission(kind: &Admit) -> Summary {
    match kind {
        Admit::Authorization(kind) => authorization(kind),
        Admit::ExecutionRequest(kind) => session(kind),
        Admit::StalePrincipal
        | Admit::DisclosureAuthorizationMismatch
        | Admit::InternalComputationDenied => PERMISSION,
        Admit::StaleScope => MISSING_ITEM,
        Admit::Parameter(_) => BAD_INPUT,
        Admit::ExpiredBasis => BUSY,
        Admit::ForeignPrincipal
        | Admit::ForeignScope
        | Admit::ScopeTypeMismatch
        | Admit::BasisUnsupported
        | Admit::ForeignBasis
        | Admit::WrongProviderBasis
        | Admit::ForeignHistoricalReceipt
        | Admit::ForeignContinuation
        | Admit::ContinuationParameterMismatch
        | Admit::ContinuationScopeMismatch
        | Admit::ContinuationProviderMismatch
        | Admit::ContinuationPageWidthUnsupported
        | Admit::LaneUnsupported
        | Admit::GraphReadPlan(_)
        | Admit::ExecutionShapeUnsupported => INTERNAL,
        _ => return Summary::from_denial(kind),
    }
    .with_report(kind)
}

impl WorthQueryUserFacingRefusal for WorthQueryEntityResolutionDenial {
    fn user_summary(&self) -> Summary {
        match self.kind() {
            Resolve::Stopped(cause) => native(&cause),
            Resolve::Refused(Refused::UnknownEntity) => MISSING_ITEM,
            Resolve::Refused(Refused::AmbiguousEntity) => AMBIGUOUS_KEY,
            Resolve::Refused(Refused::EqualityIndexUnavailable) => BUSY,
            Resolve::Refused(Refused::CorruptIdentityIndex) => STORAGE,
            Resolve::Refused(
                Refused::CandidateLimitExceeded { .. }
                | Refused::ActiveSnapshotCapacityExhausted { .. }
                | Refused::SnapshotIdentityExhausted
                | Refused::RetentionCapacityExhausted
                | Refused::RetentionIdentityExhausted,
            ) => CAPACITY,
            Resolve::Refused(
                Refused::ForeignPhase
                | Refused::PrimaryGraphNotInstalled
                | Refused::FieldNotInstalled
                | Refused::ValueEncodingRejected
                | Refused::InvalidCandidateLimit
                | Refused::ForeignResolutionTruth,
            ) => INTERNAL,
        }
        .with_report(self)
    }
}

#[cfg(feature = "persistent-naming")]
impl WorthQueryUserFacingRefusal for SessionNamingReadDenial {
    fn user_summary(&self) -> Summary {
        match self {
            Self::Query(cause) => cause.user_summary().with_report(self),
        }
    }
}
