//! Pure provider idempotency resolution denial enum.

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum WorthQueryProviderIdempotencyResolutionDenial {
    ForeignAffinity,
    PreparationBusy,
    ActiveSnapshotCapacityExhausted {
        maximum_active_snapshots: usize,
    },
    RetentionCapacityExhausted,
    RetentionIdentityExhausted,
    SnapshotIdentityExhausted,
    RecordedIntentUnverifiable,
    ExecutionDenied(
        Result<
            crate::provider_session_denial_kind::WorthQueryProviderSessionDenialKind,
            crate::provider_session_denial_kind::WorthQueryProviderSessionControlStopKind,
        >,
    ),
    NativeKeyLookup {
        index: worth_relational::facade::indexes::DerivedIndexId,
        cause: worth_relational::facade::indexes::BoundedEntityFieldLookupDenialKind,
    },
    Unavailable,
}

impl From<&'static str> for WorthQueryProviderIdempotencyResolutionDenial {
    fn from(_: &'static str) -> Self {
        Self::Unavailable
    }
}
