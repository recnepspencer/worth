use super::scope_strings::evidence_scope_as_str;

#[non_exhaustive]
#[derive(Clone, Copy, Debug, Eq, PartialEq, Ord, PartialOrd, Hash)]
pub enum WorthQueryEvidenceScope {
    BranchIntentReceipt,
    IntentDenialEvidence,
    CausalObservationTarget,
    CausalResultShapeContext,
    CausalQueryObservationReceipt,
    CausalObservationAnchor,
    CausalObservationAnchorCounters,
    CausalObservationAnchorFailure,
    CausalEvidenceReference,
    CausalEvidenceReferenceReceipt,
    CausalEvidenceReferenceResolutionCounters,
    CausalEvidenceReferenceResolutionDenial,
    CausalEvidenceReferenceIndex,
    CausalEvidenceReferenceIndexRecord,
    CausalEvidenceReferenceIndexError,
    CausalInspectionTarget,
    CausalInspectionRequest,
    CausalInspectionRequestFailure,
    CausalInspectionAdmissionSubject,
    CausalInspectionAdmissionDecision,
    CausalInspectionDecisionTraceRow,
    CausalInspectionDecisionTraceIndex,
    CausalInspectionAdmissionCounters,
    CausalInspectionAdmissionReceipt,
    CausalInspectionOutcome,
    CausalInspectionMaterializedDetail,
    CausalInspectionDeniedArtifactDetail,
    CausalInspectionArtifact,
    CausalInspectionArtifactIdentity,
    CausalInspectionPerformanceSnapshot,
}

impl WorthQueryEvidenceScope {
    pub fn as_str(self) -> &'static str {
        evidence_scope_as_str(self)
    }
}
