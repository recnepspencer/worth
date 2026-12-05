use worth_query_host::facade::{
    primary_graph::WorthQueryApplicationQueryAdmissionDenial, WorthQueryUserFacingRefusal,
};

#[test]
fn authorization_summary_retryability_follows_the_owner_disposition() {
    use worth_execution::report::Disposition;
    use worth_query_host::facade::primary_graph::{
        WorthQueryApplicationQueryAdmissionDenialKind as Admission,
        WorthQueryOperationAuthorizationDenialKind as Authorization,
        WorthQueryOperationAuthorizationRefusalKind as Refusal,
        WorthQueryProductBranchAdmissionRefusalKind as Basis,
        WorthQueryProviderSessionControlStopKind as Control,
        WorthQueryProviderSessionDenialKind as Session,
    };
    use worth_query_host::facade::{DiagnosticDetail, ReportProjection, RetryHint};

    let refusals = [
        Refusal::StaleAuthorization,
        Refusal::ForeignPhase,
        Refusal::ExpiredAuthentication,
        Refusal::ForeignRuntime,
        Refusal::StaleIncarnation,
        Refusal::StaleInstalledSchema,
        Refusal::StaleInstalledOperation,
        Refusal::InputNotAdmitted,
        Refusal::StalePrincipal,
        Refusal::StaleScope,
        Refusal::ForkCeiling,
        Refusal::ConfinedPrincipal,
        Refusal::MutationPreconditionRejected,
        Refusal::CanonicalWorkDenied,
        Refusal::TrustedTimeUnavailable,
        Refusal::InvalidOperationInput,
        Refusal::CapabilityProjectionRejected,
        Refusal::CapabilityGrantMissing,
        Refusal::CapabilityAuthorizationMissing,
        Refusal::WorkflowActorContextRequired,
        Refusal::WorkflowActorAbsent,
        Refusal::WorkflowActorComparisonMismatch,
        Refusal::WorkflowActorSourceInvalid,
        Refusal::WorkflowActorEvidenceUnavailable,
        Refusal::PurposeMismatch,
        Refusal::ExplicitDenyRuleMatched,
        Refusal::ConflictRuleMatched,
        Refusal::SeparationOfDutyRuleMatched,
        Refusal::DistinctActorRuleMatched,
        Refusal::CapabilityRequired,
        Refusal::CapabilityNotRequired,
        Refusal::CapabilityExpired,
        Refusal::ElevationRequired,
        Refusal::ElevationNotApplicable,
        Refusal::ElevationProjectionRejected,
        Refusal::ElevationExpired,
        Refusal::ElevationInactive,
        Refusal::ElevationAuditUnavailable,
        Refusal::ElevationSelfApproval,
        Refusal::ElevationApproverConflict,
        Refusal::ElevationTransitionRequired,
        Refusal::ElevationLifecycleRoleMismatch,
        Refusal::ElevationRequestRejected,
        Refusal::ElevationApprovalRejected,
        Refusal::ElevationCloseRejected,
        Refusal::MandatoryReviewRejected,
        Refusal::ElevationDurationExceeded,
        Refusal::DelegationRejected,
        Refusal::DelegationTransitionRequired,
        Refusal::DelegationDepthExceeded,
        Refusal::DelegationCycle,
        Refusal::DelegationLineageChanged,
        Refusal::AdmissionIdentityExhausted,
        Refusal::SnapshotIdentityExhausted,
        Refusal::RetentionCapacityExhausted,
        Refusal::RetentionIdentityExhausted,
        Refusal::GraphWorkAdmissionUnavailable,
        Refusal::ScopeMismatch,
        Refusal::PolicyNotInstalled,
        Refusal::InvalidInstalledPolicy,
        Refusal::RelationalObservationRejected,
        Refusal::GrantSelectionLimitExceeded,
        Refusal::BridgeEvaluationRejected,
        Refusal::InconsistentDecision,
        Refusal::PermissionDenied,
        Refusal::ActiveSnapshotCapacityExhausted {
            maximum_active_snapshots: 8,
        },
        Refusal::ProductSecurityBasis(Basis::ObservationStaleSourceHead),
        Refusal::ProductSecurityBasis(Basis::ForeignOwner),
    ];
    let stops = [
        Authorization::Stopped(Err(Control::Cancelled)),
        Authorization::Stopped(Err(Control::TimedOut)),
        Authorization::Stopped(Ok(Session::ProviderRejected)),
        Authorization::Stopped(Ok(Session::RetentionCapacityExhausted)),
    ];
    for kind in refusals
        .into_iter()
        .map(Authorization::Refused)
        .chain(stops)
    {
        let disposition = kind
            .to_operator_report(DiagnosticDetail::Redacted)
            .disposition();
        let denial = WorthQueryApplicationQueryAdmissionDenial::new(
            Admission::Authorization(kind),
            "branch-head read",
        );
        let summary = denial.user_summary();
        let retry = match disposition {
            Disposition::Retry(hint) => Some(hint),
            _ => None,
        };
        assert_eq!(summary.retry_hint(), retry, "{kind:?}");
        assert_eq!(summary.retryable(), retry.is_some(), "{kind:?}");
    }
    let stale = WorthQueryApplicationQueryAdmissionDenial::new(
        Admission::Authorization(Authorization::Refused(Refusal::StaleAuthorization)),
        "branch-head read",
    );
    assert_eq!(
        stale.user_summary().retry_hint(),
        Some(RetryHint::AfterBasisAdvance)
    );
    assert!(stale.user_summary().retryable());
}
