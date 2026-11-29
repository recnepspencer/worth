use super::scope::WorthQueryEvidenceScope;

pub(crate) fn evidence_scope_as_str(scope: WorthQueryEvidenceScope) -> &'static str {
    use WorthQueryEvidenceScope as Scope;

    match scope {
        Scope::BranchIntentReceipt => "branch-intent-receipt",
        Scope::IntentDenialEvidence => "intent-denial-evidence",
        Scope::CausalObservationTarget => "causal-observation-target",
        Scope::CausalResultShapeContext => "causal-result-shape-context",
        Scope::CausalQueryObservationReceipt => "causal-query-observation-receipt",
        Scope::CausalObservationAnchor => "causal-observation-anchor",
        Scope::CausalObservationAnchorCounters => "causal-observation-anchor-counters",
        Scope::CausalObservationAnchorFailure => "causal-observation-anchor-failure",
        Scope::CausalEvidenceReference => "causal-evidence-reference",
        Scope::CausalEvidenceReferenceReceipt => "causal-evidence-reference-receipt",
        Scope::CausalEvidenceReferenceResolutionCounters => {
            "causal-evidence-reference-resolution-counters"
        }
        Scope::CausalEvidenceReferenceResolutionDenial => {
            "causal-evidence-reference-resolution-denial"
        }
        Scope::CausalEvidenceReferenceIndex => "causal-evidence-reference-index",
        Scope::CausalEvidenceReferenceIndexRecord => "causal-evidence-reference-index-record",
        Scope::CausalEvidenceReferenceIndexError => "causal-evidence-reference-index-error",
        Scope::CausalInspectionTarget => "causal-inspection-target",
        Scope::CausalInspectionRequest => "causal-inspection-request",
        Scope::CausalInspectionRequestFailure => "causal-inspection-request-failure",
        Scope::CausalInspectionAdmissionSubject => "causal-inspection-admission-subject",
        Scope::CausalInspectionAdmissionDecision => "causal-inspection-admission-decision",
        Scope::CausalInspectionDecisionTraceRow => "causal-inspection-decision-trace-row",
        Scope::CausalInspectionDecisionTraceIndex => "causal-inspection-decision-trace-index",
        Scope::CausalInspectionAdmissionCounters => "causal-inspection-admission-counters",
        Scope::CausalInspectionAdmissionReceipt => "causal-inspection-admission-receipt",
        Scope::CausalInspectionOutcome => "causal-inspection-outcome",
        Scope::CausalInspectionMaterializedDetail => "causal-inspection-materialized-detail",
        Scope::CausalInspectionDeniedArtifactDetail => "causal-inspection-denied-artifact-detail",
        Scope::CausalInspectionArtifact => "causal-inspection-artifact",
        Scope::CausalInspectionArtifactIdentity => "causal-inspection-artifact-identity",
        Scope::CausalInspectionPerformanceSnapshot => "causal-inspection-performance-snapshot",
    }
}
