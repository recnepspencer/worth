#[derive(Clone, Copy, Debug, Eq, PartialEq)]
/// Why an exact canonical aftermath read could not return a complete answer.
///
/// Missing native index generations require explicit reconstruction. A refused
/// page cannot establish active-reversal applicability, and an inconsistent
/// relationship is never resolved by choosing a row from posting order.
pub enum WorthQueryAftermathCausalityReadDenial {
    /// The native snapshot owner could not admit another simultaneous observation.
    ActiveSnapshotCapacityExhausted { maximum_active_snapshots: usize },
    /// Retaining the exact read basis exceeded the native retention capacity.
    RetentionCapacityExhausted,
    /// The native owner could not issue another retention identity.
    RetentionIdentityExhausted,
    /// The native owner could not issue another snapshot identity.
    SnapshotIdentityExhausted,
    /// Preserves the request owner's resource refusal or cancellation/deadline stop.
    ExecutionDenied(
        Result<
            worth_query_execution_contracts::facade::WorthQueryProviderSessionDenialKind,
            worth_query_execution_contracts::facade::WorthQueryProviderSessionControlStopKind,
        >,
    ),
    /// Required canonical records or exact native history could not be resolved.
    Unavailable,
    /// Canonical relationships disagree, including multiple unconsumed reversals.
    InconsistentCanonicalRelationships,
    /// A continuation belongs to a different owner, basis, generation or selector.
    ForeignContinuation,
    /// The selected native index has no installed or exact published generation.
    IndexUnavailable {
        index_id: worth_relational::facade::indexes::DerivedIndexId,
    },
}

impl From<&'static str> for WorthQueryAftermathCausalityReadDenial {
    fn from(_: &'static str) -> Self {
        Self::Unavailable
    }
}
