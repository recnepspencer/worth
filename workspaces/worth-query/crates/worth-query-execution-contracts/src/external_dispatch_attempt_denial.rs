/// Why this runtime could not admit one runtime-affine physical attempt.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum WorthQueryExternalDispatchAttemptDenial {
    /// The committed outbox was observed on another Relational runtime.
    ForeignRelationalRuntime,
    /// The committed publication belongs to another product world.
    ForeignProductWorld,
    /// The outbox commit and its product publication name different commits.
    PublicationCommitMismatch,
    /// An inbound-completing effect carries no co-committed operation slot,
    /// so its completion could never be found by owner maintenance.
    InboundOperationSlotMissing,
    /// This runtime has no physical attempt identities left.
    AttemptIdentityExhausted,
    /// The outstanding-dispatch owner holds no entry for this effect.
    OutstandingDispatchMissing,
    /// The original dispatch's publication has not settled yet.
    OriginalPublicationPending,
    /// The outstanding-dispatch entry disagrees with the committed original.
    OutstandingDispatchMismatch,
    /// The installed limit on concurrent physical sends for this effect is
    /// reached; it frees when an in-flight send settles.
    InFlightCapacityExhausted,
    /// The Home's dispatch journal did not record the attempt, so no contact began.
    DurableAttemptRecordDenied(
        crate::durable_dispatch_record_denial::WorthQueryDurableDispatchRecordDenial,
    ),
}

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
