use worth_query_execution_contracts::facade::WorthQueryOperationAuthorizationDenialKind;
use worth_query_execution_contracts::facade::WorthQueryOperationAuthorizationRefusalKind as AuthorizationRefusal;
use worth_query_execution_contracts::facade::WorthQueryOperationAuthorizationDenial;

use super::super::WorthQueryApplicationProjectionDenialKind;

/// The specific reason a one-shot query read was refused.
///
/// No rows were returned. Stale and foreign causes mean the plan can no longer
/// be used: admit the query again.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum WorthQueryApplicationOneShotDenialKind {
    Content(worth_relational::facade::content::RelationalContentDenial),
    ExecutionRequest(crate::domain_computation::WorthQueryProviderSessionDenialKind),
    /// The plan belongs to a different runtime or is not a one-shot plan.
    ForeignPlan,
    /// The installed query changed since the plan was admitted.
    StaleInstalledQuery,
    /// The principal no longer resolves as it did.
    StalePrincipal,
    /// The request scope no longer resolves as it did.
    StaleScope,
    /// Authorization refused the read; the full denial is attached.
    Authorization(WorthQueryOperationAuthorizationDenialKind),
    /// The read was cancelled.
    Cancelled,
    /// The read reached its deadline.
    DeadlineExceeded,
    /// The basis selected for the read is not available.
    BasisUnavailable,
    /// The installed limit on concurrently active snapshots was reached.
    ActiveSnapshotCapacityExhausted {
        maximum_active_snapshots: usize,
    },
    /// No capacity remains to retain the basis.
    RetentionCapacityExhausted,
    /// The runtime ran out of basis-retention identities.
    RetentionIdentityExhausted,
    /// The runtime ran out of snapshot identities.
    SnapshotIdentityExhausted,
    /// The retained basis has expired.
    ExpiredBasis,
    /// The basis used for the read could not be released cleanly.
    BasisReleaseFailed,
    /// The predicate index the query needs is unavailable.
    PredicateIndexUnavailable,
    /// The read would exceed the result limit.
    ResultLimitExceeded,
    /// The read produced a result count the query shape does not allow.
    CardinalityMismatch,
    /// A graph traversal the query needs is unavailable.
    TraversalUnavailable,
    /// The result projection is unavailable.
    ProjectionUnavailable,
    /// A requested native expression context has unsupported installed meaning
    /// or is not an exactly-one result.
    ExpressionContextUnavailable,
    /// A requested native expression context was incomplete, withheld by
    /// disclosure, or truncated. Fresh admission may repair this observation.
    ExpressionContextIncomplete,
    /// The requested inspection backing has no bound ordinary field/relation
    /// projection (including orbit/component payloads represented elsewhere).
    ProjectionInspectionUnavailable,
    /// The actual projection is truncated or has a continuation boundary.
    ProjectionInspectionIncomplete,
    /// Projecting a result row failed.
    Projection(WorthQueryApplicationProjectionDenialKind),
    /// The read would exceed the result buffer limit.
    ResultBufferLimitExceeded,
    /// The read would exceed the work limit.
    WorkLimitExceeded,
    /// The runtime ran out of observed-source identities.
    SourceIdentityExhausted,
    /// Physical storage refused original query observation custody.
    /// Request memory, work and control refusals remain `ExecutionRequest`
    /// or the corresponding interruption kind.
    SourceObservationAllocation {
        kind: worth_execution::ExecutionPhysicalAllocationDenialKind,
        requested_payload_bytes: Option<u64>,
    },
}

/// Refusal to execute an admitted one-shot query read.
///
/// No rows were returned. [`Self::kind`] says why, [`Self::query`] names the
/// query, and [`Self::subject`] names the part of it that was refused; for
/// authorization causes, [`Self::authorization_denial`] carries the full denial.
#[derive(Clone, Debug)]
pub struct WorthQueryApplicationOneShotDenial {
    kind: WorthQueryApplicationOneShotDenialKind,
    payload: std::sync::Arc<OneShotDenialPayload>,
}

#[derive(Debug)]
pub struct OneShotDenialPayload {
    authorization_denial: Option<Box<WorthQueryOperationAuthorizationDenial>>,
    scope_freshness: Option<super::super::WorthQueryScopeFreshnessDiagnostic>,
    query: String,
    subject: String,
    custody: std::sync::OnceLock<worth_execution::ExecutionMemoryReservation>,
}

impl PartialEq for WorthQueryApplicationOneShotDenial {
    fn eq(&self, other: &Self) -> bool {
        self.kind == other.kind
            && self.payload.authorization_denial == other.payload.authorization_denial
            && self.payload.scope_freshness == other.payload.scope_freshness
            && self.payload.query == other.payload.query
            && self.payload.subject == other.payload.subject
    }
}
impl Eq for WorthQueryApplicationOneShotDenial {}

pub fn denial(
    kind: WorthQueryApplicationOneShotDenialKind,
    query: impl Into<String>,
    subject: impl Into<String>,
) -> WorthQueryApplicationOneShotDenial {
    WorthQueryApplicationOneShotDenial {
        kind,
        payload: std::sync::Arc::new(OneShotDenialPayload {
            authorization_denial: None,
            scope_freshness: None,
            query: query.into(),
            subject: subject.into(),
            custody: std::sync::OnceLock::new(),
        }),
    }
}

pub fn scope_freshness_denial(
    cause: super::super::WorthQueryScopeFreshnessDiagnostic,
    query: &str,
) -> WorthQueryApplicationOneShotDenial {
    WorthQueryApplicationOneShotDenial {
        kind: WorthQueryApplicationOneShotDenialKind::StaleScope,
        payload: std::sync::Arc::new(OneShotDenialPayload {
            authorization_denial: None,
            scope_freshness: Some(cause),
            query: query.to_owned(),
            subject: query.to_owned(),
            custody: std::sync::OnceLock::new(),
        }),
    }
}

pub fn authorization_denial(
    denial: WorthQueryOperationAuthorizationDenial,
    query: &str,
) -> WorthQueryApplicationOneShotDenial {
    let kind = match denial.kind() {
        WorthQueryOperationAuthorizationDenialKind::Refused(
            AuthorizationRefusal::ActiveSnapshotCapacityExhausted {
                maximum_active_snapshots,
            },
        ) => WorthQueryApplicationOneShotDenialKind::ActiveSnapshotCapacityExhausted {
            maximum_active_snapshots,
        },
        WorthQueryOperationAuthorizationDenialKind::Refused(
            AuthorizationRefusal::RetentionCapacityExhausted,
        ) => WorthQueryApplicationOneShotDenialKind::RetentionCapacityExhausted,
        WorthQueryOperationAuthorizationDenialKind::Refused(
            AuthorizationRefusal::RetentionIdentityExhausted,
        ) => WorthQueryApplicationOneShotDenialKind::RetentionIdentityExhausted,
        WorthQueryOperationAuthorizationDenialKind::Refused(
            AuthorizationRefusal::SnapshotIdentityExhausted,
        ) => WorthQueryApplicationOneShotDenialKind::SnapshotIdentityExhausted,
        kind => WorthQueryApplicationOneShotDenialKind::Authorization(kind),
    };
    WorthQueryApplicationOneShotDenial {
        kind,
        payload: std::sync::Arc::new(OneShotDenialPayload {
            query: query.to_owned(),
            subject: denial.subject().to_string(),
            authorization_denial: Some(Box::new(denial)),
            scope_freshness: None,
            custody: std::sync::OnceLock::new(),
        }),
    }
}

impl WorthQueryApplicationOneShotDenial {
    /// The shared payload and its one reservation live until the last denial clone drops.
    fn retain_custody(&self, hold: worth_execution::ExecutionMemoryReservation) {
        // A concurrent clone may have retained custody first. Its hold remains;
        // the rejected second hold drops and refunds at the set statement.
        let _ = self.payload.custody.set(hold);
    }

    pub const fn kind(&self) -> WorthQueryApplicationOneShotDenialKind {
        self.kind
    }

    pub fn query(&self) -> &str {
        &self.payload.query
    }

    pub fn subject(&self) -> &str {
        &self.payload.subject
    }

    /// The exact refused scope check, including the original Native lookup cause.
    pub fn scope_freshness(&self) -> Option<&super::super::WorthQueryScopeFreshnessDiagnostic> {
        self.payload.scope_freshness.as_ref()
    }

    pub fn authorization_denial(&self) -> Option<&WorthQueryOperationAuthorizationDenial> {
        self.payload.authorization_denial.as_deref()
    }
}

/// Owner stages and the complete reconstruction return through this boundary.
/// A worker's map allowance ends before its returned payload acquires custody.
pub fn retain_reconstruction_result<T>(
    lease: Option<&worth_execution::ExecutionResourceLease<'_>>,
    result: Result<T, super::super::WorthQueryManagedDerivedViewDenial>,
    on_admission_denial: impl FnOnce(
        worth_execution::LeaseDenial,
    ) -> super::super::WorthQueryManagedDerivedViewDenial,
) -> Result<T, super::super::WorthQueryManagedDerivedViewDenial> {
    use super::super::WorthQueryManagedDerivedViewDenial as Denial;
    use worth_execution::ChargedBytes;
    if let Err(Denial::ReadDenied { denial, .. }) = &result
        && denial.payload.custody.get().is_none()
    {
        let hold = worth_execution::ExecutionMemoryReservation::reserve_in_scope(
            lease,
            denial.additional_charged_bytes(),
        )
        .map_err(on_admission_denial)?;
        denial.retain_custody(hold);
    }
    result
}

#[cfg(test)]
mod tests {
    use super::{denial, WorthQueryApplicationOneShotDenialKind};

    #[test]
    fn execution_denial_preserves_query_and_internal_subject_separately() {
        let denial = denial(
            WorthQueryApplicationOneShotDenialKind::WorkLimitExceeded,
            "FrameMeasurementCoverageQuery",
            "root/relation[0]/field[0]",
        );

        assert_eq!(denial.query(), "FrameMeasurementCoverageQuery");
        assert_eq!(denial.subject(), "root/relation[0]/field[0]");
    }
}

impl worth_execution::ChargedBytes for WorthQueryApplicationOneShotDenial {
    fn additional_charged_bytes(&self) -> u64 {
        let OneShotDenialPayload {
            authorization_denial,
            scope_freshness,
            query,
            subject,
            custody: _,
        } = &*self.payload;
        // The Arc allocation contains the payload and its two reference counters.
        (worth_foundational::allocation_layout::arc_bytes::<OneShotDenialPayload>()
            .expect("sized Arc layout") as u64)
            .saturating_add(query.capacity() as u64)
            .saturating_add(subject.capacity() as u64)
            .saturating_add(
                scope_freshness
                    .as_ref()
                    .map_or(0, |stop| stop.cause.additional_charged_bytes()),
            )
            .saturating_add(authorization_denial.as_ref().map_or(0, |denial| {
                // Box<T>'s implementation counts its allocation and T's payload.
                denial.additional_charged_bytes()
            }))
    }
}

mod court_doors_for_test;

worth_query_admission::query_denial_report!(WorthQueryApplicationOneShotDenialKind, denial => {
    use worth_query_admission::query_denial_description as describe;
    use worth_execution::report::{Disposition, RetryHint};
    let (class, disposition) = match denial {
        Self::Content(cause) => return describe!("query.one_shot_read", from cause, "Application query execution was refused."),
        Self::ExecutionRequest(cause) => return describe!("query.one_shot_read", from cause, "Application query execution was refused."),
        Self::Authorization(cause) => return describe!("query.one_shot_read", from cause, "Application query execution was refused."),
        Self::Projection(cause) => return describe!("query.one_shot_read", from cause, "Application query execution was refused."),
        Self::ForeignPlan => (worth_execution::report::DenialClass::Authorization, Disposition::Reauthorize),
        Self::StaleInstalledQuery | Self::StalePrincipal | Self::StaleScope => (worth_execution::report::DenialClass::Conflict, Disposition::Retry(RetryHint::AfterBasisAdvance)),
        Self::Cancelled => (worth_execution::report::DenialClass::Cancelled, Disposition::Final),
        Self::DeadlineExceeded => (worth_execution::report::DenialClass::DeadlineElapsed, Disposition::Final),
        Self::RetentionCapacityExhausted | Self::RetentionIdentityExhausted | Self::SnapshotIdentityExhausted | Self::ResultLimitExceeded | Self::ResultBufferLimitExceeded | Self::WorkLimitExceeded | Self::SourceIdentityExhausted | Self::ActiveSnapshotCapacityExhausted{..} => (worth_execution::report::DenialClass::Exhausted, Disposition::Final),
        Self::CardinalityMismatch | Self::SourceObservationAllocation{..} => (worth_execution::report::DenialClass::Defect, Disposition::Escalate),
        Self::BasisUnavailable | Self::ExpiredBasis | Self::BasisReleaseFailed | Self::PredicateIndexUnavailable | Self::TraversalUnavailable | Self::ProjectionUnavailable | Self::ExpressionContextUnavailable | Self::ExpressionContextIncomplete | Self::ProjectionInspectionUnavailable | Self::ProjectionInspectionIncomplete => (worth_execution::report::DenialClass::Unavailable, Disposition::Retry(RetryHint::AfterBackoff)),
    };
    worth_query_admission::integration::denial_report::DenialDescription::new(
        describe!(@code "query.one_shot_read"), class, "Application query execution was refused.",
    ).with_disposition(disposition)
}; denial => match denial {
    Self::Content(cause) => Some(cause),
    Self::ExecutionRequest(cause) => Some(cause),
    Self::Authorization(cause) => Some(cause),
    Self::Projection(cause) => Some(cause),
    _ => None,
});

worth_query_admission::query_denial_report!(WorthQueryApplicationOneShotDenial, denial => {
    use worth_query_admission::integration::denial_report::DenialDescription;
    denial.authorization_denial().map_or_else(
        || DenialDescription::forward(&denial.kind),
        |cause| DenialDescription::forward(cause),
    )
}; denial => denial.authorization_denial().map(|cause| cause as &dyn std::error::Error)
    .or(Some(&denial.kind)));
