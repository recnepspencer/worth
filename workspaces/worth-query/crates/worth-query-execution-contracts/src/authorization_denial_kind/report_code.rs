use crate::authorization_denial_kind::WorthQueryOperationAuthorizationRefusalKind;
use worth_execution::report::ReportCode;
use worth_query_admission::query_denial_description as describe;

impl WorthQueryOperationAuthorizationRefusalKind {
    pub(super) const fn code(&self) -> ReportCode {
        match self {
            Self::ForeignPhase => describe!(@code "query.authorization.foreign-phase"),
            Self::ExpiredAuthentication => {
                describe!(@code "query.authorization.expired-authentication")
            }
            Self::ForeignRuntime => describe!(@code "query.authorization.foreign-runtime"),
            Self::StaleIncarnation => describe!(@code "query.authorization.stale-incarnation"),
            Self::StaleInstalledSchema => {
                describe!(@code "query.authorization.stale-installed-schema")
            }
            Self::StaleInstalledOperation => {
                describe!(@code "query.authorization.stale-installed-operation")
            }
            Self::StalePrincipal => describe!(@code "query.authorization.stale-principal"),
            Self::StaleScope => describe!(@code "query.authorization.stale-scope"),
            Self::ForkCeiling => describe!(@code "query.authorization.fork-ceiling"),
            Self::ConfinedPrincipal => describe!(@code "query.authorization.confined-principal"),
            Self::MutationPreconditionRejected => {
                describe!(@code "query.authorization.mutation-precondition-rejected")
            }
            Self::CanonicalWorkDenied => {
                describe!(@code "query.authorization.canonical-work-denied")
            }
            Self::TrustedTimeUnavailable => {
                describe!(@code "query.authorization.trusted-time-unavailable")
            }
            Self::InputNotAdmitted => describe!(@code "query.authorization.input-not-admitted"),
            Self::InvalidOperationInput => {
                describe!(@code "query.authorization.invalid-operation-input")
            }
            Self::CapabilityProjectionRejected => {
                describe!(@code "query.authorization.capability-projection-rejected")
            }
            Self::CapabilityGrantMissing => {
                describe!(@code "query.authorization.capability-grant-missing")
            }
            Self::CapabilityAuthorizationMissing => {
                describe!(@code "query.authorization.capability-authorization-missing")
            }
            Self::PurposeMismatch => describe!(@code "query.authorization.purpose-mismatch"),
            Self::ExplicitDenyRuleMatched => {
                describe!(@code "query.authorization.explicit-deny-rule-matched")
            }
            Self::ConflictRuleMatched => {
                describe!(@code "query.authorization.conflict-rule-matched")
            }
            Self::SeparationOfDutyRuleMatched => {
                describe!(@code "query.authorization.separation-of-duty-rule-matched")
            }
            Self::DistinctActorRuleMatched => {
                describe!(@code "query.authorization.distinct-actor-rule-matched")
            }
            Self::CapabilityRequired => describe!(@code "query.authorization.capability-required"),
            Self::CapabilityNotRequired => {
                describe!(@code "query.authorization.capability-not-required")
            }
            Self::CapabilityExpired => describe!(@code "query.authorization.capability-expired"),
            Self::ElevationRequired => describe!(@code "query.authorization.elevation-required"),
            Self::ElevationNotApplicable => {
                describe!(@code "query.authorization.elevation-not-applicable")
            }
            Self::ElevationProjectionRejected => {
                describe!(@code "query.authorization.elevation-projection-rejected")
            }
            Self::ElevationExpired => describe!(@code "query.authorization.elevation-expired"),
            Self::ElevationAuditUnavailable => {
                describe!(@code "query.authorization.elevation-audit-unavailable")
            }
            Self::ElevationInactive => describe!(@code "query.authorization.elevation-inactive"),
            Self::ElevationSelfApproval => {
                describe!(@code "query.authorization.elevation-self-approval")
            }
            Self::ElevationApproverConflict => {
                describe!(@code "query.authorization.elevation-approver-conflict")
            }
            Self::ElevationTransitionRequired => {
                describe!(@code "query.authorization.elevation-transition-required")
            }
            Self::ElevationLifecycleRoleMismatch => {
                describe!(@code "query.authorization.elevation-lifecycle-role-mismatch")
            }
            Self::ElevationRequestRejected => {
                describe!(@code "query.authorization.elevation-request-rejected")
            }
            Self::ElevationApprovalRejected => {
                describe!(@code "query.authorization.elevation-approval-rejected")
            }
            Self::ElevationCloseRejected => {
                describe!(@code "query.authorization.elevation-close-rejected")
            }
            Self::MandatoryReviewRejected => {
                describe!(@code "query.authorization.mandatory-review-rejected")
            }
            Self::ElevationDurationExceeded => {
                describe!(@code "query.authorization.elevation-duration-exceeded")
            }
            Self::DelegationRejected => describe!(@code "query.authorization.delegation-rejected"),
            Self::DelegationTransitionRequired => {
                describe!(@code "query.authorization.delegation-transition-required")
            }
            Self::DelegationDepthExceeded => {
                describe!(@code "query.authorization.delegation-depth-exceeded")
            }
            Self::DelegationCycle => describe!(@code "query.authorization.delegation-cycle"),
            Self::DelegationLineageChanged => {
                describe!(@code "query.authorization.delegation-lineage-changed")
            }
            Self::StaleAuthorization => describe!(@code "query.authorization.stale-authorization"),
            Self::ProductSecurityBasis(_) => {
                describe!(@code "query.authorization.product-security-basis")
            }
            Self::AdmissionIdentityExhausted => {
                describe!(@code "query.authorization.admission-identity-exhausted")
            }
            Self::ActiveSnapshotCapacityExhausted { .. } => {
                describe!(@code "query.authorization.active-snapshot-capacity-exhausted")
            }
            Self::SnapshotIdentityExhausted => {
                describe!(@code "query.authorization.snapshot-identity-exhausted")
            }
            Self::RetentionCapacityExhausted => {
                describe!(@code "query.authorization.retention-capacity-exhausted")
            }
            Self::RetentionIdentityExhausted => {
                describe!(@code "query.authorization.retention-identity-exhausted")
            }
            Self::GraphWorkAdmissionUnavailable => {
                describe!(@code "query.authorization.graph-work-admission-unavailable")
            }
            Self::ScopeMismatch => describe!(@code "query.authorization.scope-mismatch"),
            Self::PolicyNotInstalled => describe!(@code "query.authorization.policy-not-installed"),
            Self::InvalidInstalledPolicy => {
                describe!(@code "query.authorization.invalid-installed-policy")
            }
            Self::RelationalObservationRejected => {
                describe!(@code "query.authorization.relational-observation-rejected")
            }
            Self::GrantSelectionLimitExceeded => {
                describe!(@code "query.authorization.grant-selection-limit-exceeded")
            }
            Self::BridgeEvaluationRejected => {
                describe!(@code "query.authorization.bridge-evaluation-rejected")
            }
            Self::InconsistentDecision => {
                describe!(@code "query.authorization.inconsistent-decision")
            }
            Self::WorkflowActorContextRequired => {
                describe!(@code "query.authorization.workflow-actor-context-required")
            }
            Self::WorkflowActorAbsent => {
                describe!(@code "query.authorization.workflow-actor-absent")
            }
            Self::WorkflowActorComparisonMismatch => {
                describe!(@code "query.authorization.workflow-actor-comparison-mismatch")
            }
            Self::WorkflowActorSourceInvalid => {
                describe!(@code "query.authorization.workflow-actor-source-invalid")
            }
            Self::WorkflowActorEvidenceUnavailable => {
                describe!(@code "query.authorization.workflow-actor-evidence-unavailable")
            }
            Self::PermissionDenied => describe!(@code "query.authorization.permission-denied"),
        }
    }
}
