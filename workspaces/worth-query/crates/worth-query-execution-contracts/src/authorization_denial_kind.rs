//! Typed authorization denial kind and refusal vocabulary.

use crate::product_branch_denial::{
    WorthQueryProductBranchAdmissionDenial, WorthQueryProductBranchAdmissionRefusalKind,
};
use crate::provider_session_denial_kind::{
    WorthQueryProviderSessionControlStopKind, WorthQueryProviderSessionDenialKind,
};

/// The specific reason authorization refused an operation or query.
///
/// Families: cancellation and deadline; stale installed meaning, principal,
/// scope, or authorization; capability, policy, and rule outcomes; elevation
/// and delegation lifecycle; basis, capacity, and identity exhaustion; and
/// internal consistency failures. Every kind is decided at admission, before
/// any effect.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum WorthQueryOperationAuthorizationDenialKind {
    Stopped(Result<WorthQueryProviderSessionDenialKind, WorthQueryProviderSessionControlStopKind>),
    Refused(WorthQueryOperationAuthorizationRefusalKind),
}

/// An authorization refusal decided from principal, scope and installed policy facts.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum WorthQueryOperationAuthorizationRefusalKind {
    /// The supplied phase belongs to another installed runtime.
    ForeignPhase,
    /// The principal's authentication has expired.
    ExpiredAuthentication,
    /// The authorization material belongs to a different runtime.
    ForeignRuntime,
    /// Authority was issued by an earlier admission of this same Home.
    StaleIncarnation,
    /// The installed schema binding changed since the material was admitted.
    StaleInstalledSchema,
    /// The installed operation changed or is no longer installed.
    StaleInstalledOperation,
    /// The admission brand carries a different input type than installation.
    InputNotAdmitted,
    /// The principal no longer resolves as it did.
    StalePrincipal,
    /// The request scope no longer resolves as it did.
    StaleScope,
    /// The fork's ceiling does not reach this far: its origin, live production,
    /// its forker or an ancestor fork's forker does not hold the authority.
    ForkCeiling,
    /// The principal is confined to another environment than this branch's.
    ConfinedPrincipal,
    /// A declared mutation precondition did not hold.
    MutationPreconditionRejected,
    /// The bounded canonical work for the decision was refused.
    CanonicalWorkDenied,
    /// A structural failure in the caller's execution retains its native cause.
    /// The trusted clock needed for the decision was unavailable.
    TrustedTimeUnavailable,
    /// The operation input could not be evaluated for authorization.
    InvalidOperationInput,
    /// The capability projection read for the decision was rejected.
    CapabilityProjectionRejected,
    /// No capability grant covers the principal for this action.
    CapabilityGrantMissing,
    /// The action needs a capability authorization that was not presented.
    CapabilityAuthorizationMissing,
    WorkflowActorContextRequired,
    WorkflowActorAbsent,
    WorkflowActorComparisonMismatch,
    WorkflowActorSourceInvalid,
    WorkflowActorEvidenceUnavailable,
    /// The declared purpose does not match the grant.
    PurposeMismatch,
    /// An installed deny rule matched.
    ExplicitDenyRuleMatched,
    /// An installed conflict rule matched.
    ConflictRuleMatched,
    /// An installed separation-of-duty rule matched.
    SeparationOfDutyRuleMatched,
    /// An installed distinct-actor rule matched.
    DistinctActorRuleMatched,
    /// The operation requires a capability and none was used.
    CapabilityRequired,
    /// A capability lane was used for an operation that requires no capability.
    CapabilityNotRequired,
    /// The capability grant has expired.
    CapabilityExpired,
    /// The action requires an approved elevation.
    ElevationRequired,
    /// An approved elevation was presented for a capability that declares none.
    ElevationNotApplicable,
    /// The elevation state read for the decision was rejected.
    ElevationProjectionRejected,
    /// The elevation has expired.
    ElevationExpired,
    /// The elevation is not active.
    ElevationInactive,
    /// The Home could not record the mandatory emergency-access audit entry.
    ElevationAuditUnavailable,
    /// The requester tried to approve their own elevation.
    ElevationSelfApproval,
    /// The approver conflicts with the elevation request.
    ElevationApproverConflict,
    /// The action must go through the elevation lifecycle transition.
    ElevationTransitionRequired,
    /// The operation's role in the elevation lifecycle does not match its use.
    ElevationLifecycleRoleMismatch,
    /// The elevation request was rejected.
    ElevationRequestRejected,
    /// The elevation approval was rejected.
    ElevationApprovalRejected,
    /// Closing the elevation was rejected.
    ElevationCloseRejected,
    /// A mandatory review was rejected.
    MandatoryReviewRejected,
    /// The requested elevation exceeds the permitted duration.
    ElevationDurationExceeded,
    /// The delegation was rejected.
    DelegationRejected,
    /// The action must go through its delegation or revocation transition.
    DelegationTransitionRequired,
    /// The delegation chain is deeper than permitted.
    DelegationDepthExceeded,
    /// The delegation chain contains a cycle.
    DelegationCycle,
    /// The delegation lineage changed since it was observed.
    DelegationLineageChanged,
    /// Previously admitted authorization is no longer current.
    StaleAuthorization,
    /// The security basis on the product branch could not be admitted.
    ProductSecurityBasis(WorthQueryProductBranchAdmissionRefusalKind),
    /// The runtime ran out of admission identities.
    AdmissionIdentityExhausted,
    /// The installed limit on concurrently active snapshots was reached.
    ActiveSnapshotCapacityExhausted {
        maximum_active_snapshots: usize,
    },
    /// The runtime ran out of snapshot identities.
    SnapshotIdentityExhausted,
    /// No capacity remains to retain the authorization basis.
    RetentionCapacityExhausted,
    /// The runtime ran out of basis-retention identities.
    RetentionIdentityExhausted,
    /// Graph work for the decision could not be admitted.
    GraphWorkAdmissionUnavailable,
    /// The request scope is outside what the grant covers.
    ScopeMismatch,
    /// The policy the decision needs is not installed.
    PolicyNotInstalled,
    /// The installed policy is invalid.
    InvalidInstalledPolicy,
    /// A Relational observation needed for the decision was rejected.
    RelationalObservationRejected,
    /// Selecting grants exceeded the installed bound.
    GrantSelectionLimitExceeded,
    /// The Runtime Bridge rejected the policy evaluation.
    BridgeEvaluationRejected,
    /// The authorization material disagreed with itself; the decision is refused.
    InconsistentDecision,
    /// The installed policy evaluated and did not allow the action.
    PermissionDenied,
}

/// Why an admitted operation's own request authority lapsed after admission.
///
/// These are the only causes current-authority revalidation can report, so a
/// later phase that must answer with its own refusal matches every cause
/// exactly rather than folding an open authorization kind.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum WorthQueryAdmissionLapse {
    /// The admitted request was cancelled.
    Cancelled,
    /// The admitted request reached its deadline.
    DeadlineExceeded,
    /// The admitted principal's authentication expired.
    AuthenticationExpired,
}

impl WorthQueryAdmissionLapse {
    pub const fn denial_kind(self) -> WorthQueryOperationAuthorizationDenialKind {
        match self {
            Self::Cancelled => WorthQueryOperationAuthorizationDenialKind::Stopped(Err(
                WorthQueryProviderSessionControlStopKind::Cancelled,
            )),
            Self::DeadlineExceeded => WorthQueryOperationAuthorizationDenialKind::Stopped(Err(
                WorthQueryProviderSessionControlStopKind::TimedOut,
            )),
            Self::AuthenticationExpired => WorthQueryOperationAuthorizationDenialKind::Refused(
                WorthQueryOperationAuthorizationRefusalKind::ExpiredAuthentication,
            ),
        }
    }
}

impl From<WorthQueryProductBranchAdmissionDenial> for WorthQueryOperationAuthorizationDenialKind {
    fn from(denial: WorthQueryProductBranchAdmissionDenial) -> Self {
        match denial.into_refusal_kind() {
            Ok(refusal) => Self::Refused(
                WorthQueryOperationAuthorizationRefusalKind::ProductSecurityBasis(refusal),
            ),
            Err(stop) => Self::Stopped(stop),
        }
    }
}

use worth_execution::report::Disposition::{Escalate, Retry};
use worth_execution::report::RetryHint::{AfterBackoff, AfterBasisAdvance, WithFreshAuthority};

worth_query_admission::query_denial_report!(WorthQueryOperationAuthorizationDenialKind, denial => {
    use worth_query_admission::integration::denial_report::DenialDescription;
    use worth_query_admission::query_denial_description as describe;
    let (cause, code): (&dyn worth_execution::report::Reportable, _) = match denial {
        Self::Stopped(Ok(cause)) => (cause, describe!(@code "query.authorization.execution-request")),
        Self::Stopped(Err(cause @ WorthQueryProviderSessionControlStopKind::Cancelled)) =>
            (cause, describe!(@code "query.authorization.cancelled")),
        Self::Stopped(Err(cause @ WorthQueryProviderSessionControlStopKind::TimedOut)) =>
            (cause, describe!(@code "query.authorization.deadline-exceeded")),
        Self::Refused(cause) => return DenialDescription::forward(cause),
    };
    DenialDescription::from_cause(code, "Query authorization stopped during execution.", cause)
}; denial => match denial {
    Self::Stopped(Ok(cause)) => Some(cause),
    Self::Stopped(Err(cause)) => Some(cause),
    Self::Refused(cause) => Some(cause),
});

worth_query_admission::query_denial_report!(
    WorthQueryOperationAuthorizationRefusalKind, denial => {
    use worth_query_admission::integration::denial_report::DenialDescription;
    use worth_execution::report::{DenialClass, Disposition};
    let (class, disposition) = match denial {
        Self::ProductSecurityBasis(cause) => return DenialDescription::from_cause(denial.code(), "The authorization basis was refused.", cause),
        Self::ExpiredAuthentication => (DenialClass::Authorization, Retry(WithFreshAuthority)),
        Self::StaleIncarnation | Self::StaleInstalledSchema | Self::StaleInstalledOperation
        | Self::StalePrincipal | Self::StaleScope | Self::StaleAuthorization
        | Self::DelegationLineageChanged => (DenialClass::Conflict, Retry(AfterBasisAdvance)),
        Self::CanonicalWorkDenied | Self::GrantSelectionLimitExceeded => (DenialClass::Exhausted, Disposition::Final),
        Self::ActiveSnapshotCapacityExhausted { .. } | Self::RetentionCapacityExhausted
        | Self::WorkflowActorEvidenceUnavailable | Self::TrustedTimeUnavailable
        | Self::GraphWorkAdmissionUnavailable | Self::ElevationAuditUnavailable => (DenialClass::Unavailable, Retry(AfterBackoff)),
        Self::SnapshotIdentityExhausted | Self::RetentionIdentityExhausted
        | Self::AdmissionIdentityExhausted | Self::PolicyNotInstalled => (DenialClass::Unavailable, Disposition::Escalate),
        Self::InvalidOperationInput => (DenialClass::InvalidInput, Disposition::CorrectInput),
        Self::InputNotAdmitted | Self::ForeignPhase | Self::CapabilityProjectionRejected
        | Self::ElevationProjectionRejected | Self::InvalidInstalledPolicy
        | Self::RelationalObservationRejected | Self::BridgeEvaluationRejected
        | Self::WorkflowActorSourceInvalid | Self::InconsistentDecision => (DenialClass::Defect, Disposition::Escalate),
        Self::ForeignRuntime | Self::MutationPreconditionRejected
        | Self::CapabilityGrantMissing | Self::CapabilityAuthorizationMissing
        | Self::WorkflowActorContextRequired | Self::WorkflowActorAbsent
        | Self::WorkflowActorComparisonMismatch | Self::PurposeMismatch
        | Self::ExplicitDenyRuleMatched | Self::ConflictRuleMatched
        | Self::SeparationOfDutyRuleMatched | Self::DistinctActorRuleMatched
        | Self::CapabilityRequired | Self::CapabilityNotRequired | Self::CapabilityExpired
        | Self::ElevationRequired | Self::ElevationNotApplicable | Self::ElevationExpired
        | Self::ElevationInactive | Self::ElevationSelfApproval | Self::ElevationApproverConflict
        | Self::ElevationTransitionRequired | Self::ElevationLifecycleRoleMismatch
        | Self::ElevationRequestRejected | Self::ElevationApprovalRejected
        | Self::ElevationCloseRejected | Self::MandatoryReviewRejected | Self::ElevationDurationExceeded
        | Self::DelegationRejected | Self::DelegationTransitionRequired | Self::DelegationDepthExceeded
        | Self::DelegationCycle | Self::ScopeMismatch | Self::PermissionDenied
        | Self::ForkCeiling | Self::ConfinedPrincipal => (DenialClass::Authorization, Disposition::Reauthorize),
    };
    DenialDescription::new(denial.code(), class, "Query authorization refused the request.")
        .with_disposition(disposition)
}; denial => match denial {
    Self::ProductSecurityBasis(cause) => Some(cause),
    _ => None,
});

mod report_code;
