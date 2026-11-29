use super::WorthQueryExternalDispatchAttemptDenial;

worth_query_admission::query_denial_report!(
    WorthQueryExternalDispatchAttemptDenial,
    "query.dispatch.attempt", "The physical dispatch attempt could not be admitted.",
    match {
        Self::DurableAttemptRecordDenied(cause) => (from cause),
        Self::ForeignRelationalRuntime | Self::ForeignProductWorld => (Authorization),
        Self::PublicationCommitMismatch | Self::OutstandingDispatchMismatch => (Conflict),
        Self::InboundOperationSlotMissing | Self::OutstandingDispatchMissing => (NotFound),
        Self::AttemptIdentityExhausted => (Exhausted),
        Self::OriginalPublicationPending | Self::InFlightCapacityExhausted =>
            (Unavailable, worth_execution::report::Disposition::Retry(worth_execution::report::RetryHint::AfterBackoff)),
    }
);
