/// Why Query could not establish an authoritative committed outbox row.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum WorthQueryCommittedDispatchOutboxReadDenial {
    ReadExecution(
        Result<
            crate::provider_session_denial_kind::WorthQueryProviderSessionDenialKind,
            crate::provider_session_denial_kind::WorthQueryProviderSessionControlStopKind,
        >,
    ),
    ForeignPhase,
    ForeignRuntime,
    Missing,
    AmbiguousCorrelation,
    PendingPublication,
    CommittedIndexUnavailable,
    WrongRecordKind,
    NotAuthoritative,
    ExactCommitUnavailable,
    ActiveSnapshotCapacityExhausted {
        maximum_active_snapshots: usize,
    },
    SnapshotIdentityExhausted,
    Malformed,
    CommitMismatch,
    RecordMismatch,
}

worth_query_admission::query_denial_report!(
    WorthQueryCommittedDispatchOutboxReadDenial,
    "query.dispatch.owner_read", "The committed dispatch record could not be read.",
    match {
        Self::ReadExecution(Ok(cause)) => (from cause),
        Self::ReadExecution(Err(cause)) => (from cause),
        Self::PendingPublication | Self::CommittedIndexUnavailable | Self::ActiveSnapshotCapacityExhausted { .. } =>
            (Unavailable, worth_execution::report::Disposition::Retry(worth_execution::report::RetryHint::AfterBackoff)),
        Self::Missing | Self::ExactCommitUnavailable => (NotFound),
        Self::SnapshotIdentityExhausted => (Exhausted),
        Self::ForeignPhase | Self::ForeignRuntime => (Authorization),
        Self::AmbiguousCorrelation | Self::WrongRecordKind | Self::NotAuthoritative | Self::Malformed
        | Self::CommitMismatch | Self::RecordMismatch => (Defect),
    }
);
