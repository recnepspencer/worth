use crate::authorization_denial::WorthQueryOperationAuthorizationDenial;
use worth_query_execution_contracts::facade::WorthQueryOperationAuthorizationDenialKind;

/// The specific reason reading the next page of a continuation was refused.
///
/// No page was returned. Stale, foreign, and generation causes mean the
/// continuation can no longer be used: run the query again. Capacity, limit,
/// cancellation, and deadline causes concern this attempt only.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum WorthQueryApplicationContinuationDenialKind {
    Content(worth_relational::facade::content::RelationalContentDenial),
    ExecutionRequest(worth_query_execution_contracts::facade::WorthQueryProviderSessionDenialKind),
    /// The continuation belongs to a different plan or runtime.
    ForeignPlan,
    /// The installed query changed since the continuation was issued.
    StaleInstalledQuery,
    /// The principal no longer resolves as it did.
    StalePrincipal,
    /// The request scope no longer resolves as it did.
    StaleScope,
    /// Authorization refused the page; the full denial is attached.
    Authorization(WorthQueryOperationAuthorizationDenialKind),
    /// The read was cancelled.
    Cancelled,
    /// The read reached its deadline.
    DeadlineExceeded,
    /// The retained basis for the continuation is not available.
    BasisUnavailable,
    /// No capacity remains to retain the basis.
    RetentionCapacityExhausted,
    /// The runtime ran out of basis-retention identities.
    RetentionIdentityExhausted,
    /// The runtime ran out of snapshot identities.
    SnapshotIdentityExhausted,
    /// The retained basis has expired.
    ExpiredBasis,
    /// The basis used for the page could not be released cleanly.
    BasisReleaseFailed,
    /// The predicate index the query needs is unavailable.
    PredicateIndexUnavailable,
    /// The page would exceed the result limit.
    ResultLimitExceeded,
    /// The read produced a result count the query shape does not allow.
    CardinalityMismatch,
    /// A graph traversal the query needs is unavailable.
    TraversalUnavailable,
    /// The ordered index the continuation seeks through is unavailable.
    ContinuationIndexUnavailable,
    /// The continuation's resume boundary was rejected.
    ContinuationBoundaryRejected,
    /// The requested page width is not valid for this continuation.
    ContinuationPageWidthInvalid,
    /// The index generation changed since the continuation was issued.
    ContinuationGenerationChanged,
    /// The result projection is unavailable.
    ProjectionUnavailable,
    /// Projecting a result row failed.
    Projection(worth_query_execution_contracts::facade::WorthQueryApplicationProjectionDenialKind),
    /// The page would exceed the result buffer limit.
    ResultBufferLimitExceeded,
    /// The page would exceed the work limit.
    WorkLimitExceeded,
}

/// Refusal to read the next page of a query continuation.
///
/// No page was returned. [`Self::kind`] says why; for authorization causes,
/// [`Self::authorization_denial`] carries the full denial.
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct WorthQueryApplicationContinuationDenial {
    kind: Box<WorthQueryApplicationContinuationDenialKind>,
    authorization_denial: Option<Box<WorthQueryOperationAuthorizationDenial>>,
    subject: String,
}

impl WorthQueryApplicationContinuationDenial {
    pub fn new(
        kind: WorthQueryApplicationContinuationDenialKind,
        subject: impl Into<String>,
    ) -> Self {
        Self {
            kind: Box::new(kind),
            authorization_denial: None,
            subject: subject.into(),
        }
    }

    pub fn from_authorization(denial: WorthQueryOperationAuthorizationDenial) -> Self {
        Self {
            kind: Box::new(WorthQueryApplicationContinuationDenialKind::Authorization(
                denial.kind(),
            )),
            subject: denial.subject().to_string(),
            authorization_denial: Some(Box::new(denial)),
        }
    }

    pub const fn kind(&self) -> WorthQueryApplicationContinuationDenialKind {
        *self.kind
    }

    pub fn subject(&self) -> &str {
        &self.subject
    }

    pub fn authorization_denial(&self) -> Option<&WorthQueryOperationAuthorizationDenial> {
        self.authorization_denial.as_deref()
    }
}

worth_query_admission::query_denial_report!(WorthQueryApplicationContinuationDenialKind, denial => {
    use worth_query_admission::query_denial_description as describe;
    use worth_execution::report::{Disposition, RetryHint};
    let (class, disposition) = match denial {
        Self::Content(cause) => return describe!("query.continuation_read", from cause, "Application query execution was refused."),
        Self::ExecutionRequest(cause) => return describe!("query.continuation_read", from cause, "Application query execution was refused."),
        Self::Authorization(cause) => return describe!("query.continuation_read", from cause, "Application query execution was refused."),
        Self::Projection(cause) => return describe!("query.continuation_read", from cause, "Application query execution was refused."),
        Self::ForeignPlan => (worth_execution::report::DenialClass::Authorization, Disposition::Reauthorize),
        Self::StaleInstalledQuery | Self::StalePrincipal | Self::StaleScope | Self::ContinuationGenerationChanged => (worth_execution::report::DenialClass::Conflict, Disposition::Retry(RetryHint::AfterBasisAdvance)),
        Self::Cancelled => (worth_execution::report::DenialClass::Cancelled, Disposition::Final),
        Self::DeadlineExceeded => (worth_execution::report::DenialClass::DeadlineElapsed, Disposition::Final),
        Self::RetentionCapacityExhausted | Self::RetentionIdentityExhausted | Self::SnapshotIdentityExhausted | Self::ResultLimitExceeded | Self::ResultBufferLimitExceeded | Self::WorkLimitExceeded => (worth_execution::report::DenialClass::Exhausted, Disposition::Final),
        Self::CardinalityMismatch => (worth_execution::report::DenialClass::Defect, Disposition::Escalate),
        Self::BasisUnavailable | Self::ExpiredBasis | Self::BasisReleaseFailed | Self::PredicateIndexUnavailable | Self::TraversalUnavailable | Self::ProjectionUnavailable | Self::ContinuationIndexUnavailable => (worth_execution::report::DenialClass::Unavailable, Disposition::Retry(RetryHint::AfterBackoff)),
        Self::ContinuationBoundaryRejected | Self::ContinuationPageWidthInvalid => (worth_execution::report::DenialClass::InvalidInput, Disposition::CorrectInput),
    };
    worth_query_admission::integration::denial_report::DenialDescription::new(
        describe!(@code "query.continuation_read"), class, "Application query execution was refused.",
    ).with_disposition(disposition)
}; denial => match denial {
    Self::Content(cause) => Some(cause),
    Self::ExecutionRequest(cause) => Some(cause),
    Self::Authorization(cause) => Some(cause),
    Self::Projection(cause) => Some(cause),
    _ => None,
});

worth_query_admission::query_denial_report!(WorthQueryApplicationContinuationDenial, denial => {
    use worth_query_admission::integration::denial_report::DenialDescription;
    denial.authorization_denial().map_or_else(
        || DenialDescription::forward(denial.kind.as_ref()),
        |cause| DenialDescription::forward(cause),
    )
}; denial => denial.authorization_denial().map(|cause| cause as &dyn std::error::Error)
    .or(Some(denial.kind.as_ref())));
