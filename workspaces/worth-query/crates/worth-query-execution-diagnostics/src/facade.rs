//! Explicit internal contract for Query execution diagnostic identity and
//! causal inspection protocols.

pub mod evidence_identity {
    pub use crate::evidence_identity::{
        canonical_hash_parts, digest_hash_parts, worth_query_evidence_identity,
        WorthQueryAuthorityLane, WorthQueryEvidenceIdentity,
        WorthQueryEvidenceIdentityComparisonError, WorthQueryEvidenceIdentityDerivationDenial,
        WorthQueryEvidenceIdentityEncoder, WorthQueryEvidenceIdentityKey,
        WorthQueryEvidenceIdentityScheme, WorthQueryEvidenceScope, WorthQueryEvidenceTag,
        WorthQueryReadExecutionEngine,
    };
}

pub mod causal_inspection {
    pub use crate::causal_inspection::{
        admit_causal_inspection, anchor_causal_observation, causal_evidence_inventory_rows,
        causal_evidence_reference_index, causal_evidence_reference_index_record,
        causal_inspection_target, identity, integration, inventory, materialization,
        materialize_admitted_causal_inspection, materialize_advisory_causal_inspection,
        materialize_denied_causal_inspection, observation_identity, request_causal_inspection,
        resolve_causal_evidence_references, resolve_indexed_causal_evidence_references,
        AdmittedCausalInspection, AdmittedQueryCausalInspectionArtifact, AdvisoryCausalInspection,
        AdvisoryQueryCausalInspectionArtifact, CausalDecisionTraceIndex, CausalDecisionTraceRow,
        CausalEvidenceFamily, CausalEvidenceInventoryRow, CausalEvidenceOwner,
        CausalEvidenceReference, CausalEvidenceReferenceDigest, CausalEvidenceReferenceIndex,
        CausalEvidenceReferenceIndexError, CausalEvidenceReferenceIndexErrorKind,
        CausalEvidenceReferenceIndexRecord, CausalEvidenceReferenceReceipt,
        CausalEvidenceReferenceResolution, CausalEvidenceReferenceResolutionCounters,
        CausalEvidenceReferenceResolutionDenial, CausalEvidenceReferenceSet, CausalInspection,
        CausalInspectionAdmissionCounters, CausalInspectionAdmissionDecision,
        CausalInspectionAdmissionDecisionKind, CausalInspectionAdmissionReceipt,
        CausalInspectionAdmissionSubject, CausalInspectionAdvisoryKind,
        CausalInspectionArtifactDecisionTrace, CausalInspectionArtifactIntegrity,
        CausalInspectionArtifactKind, CausalInspectionBasisMismatch,
        CausalInspectionBoundaryEnvelopeCategory, CausalInspectionBridgeConstructionDenial,
        CausalInspectionConstructionStop, CausalInspectionEstimatedCost,
        CausalInspectionExplanationFamily, CausalInspectionMaterializationError,
        CausalInspectionMaterializationErrorKind, CausalInspectionMaterializationPolicy,
        CausalInspectionPerformanceEnvelope, CausalInspectionPlan, CausalInspectionPlanError,
        CausalInspectionPlanErrorKind, CausalInspectionPlanExplanation, CausalInspectionProofFlow,
        CausalInspectionReason, CausalInspectionRedactionPolicy, CausalInspectionRequest,
        CausalInspectionRequestError, CausalInspectionRequestErrorKind, CausalInspectionRichness,
        CausalInspectionSupport, CausalInspectionSupportExplanation,
        CausalInspectionSupportPosture, CausalInspectionSupportRow,
        CausalInspectionSupportRowPosture, CausalInspectionTarget, CausalInspectionViolationKind,
        CausalMaterializationReceipt, CausalObservationAnchor, CausalObservationAnchorCounters,
        CausalObservationAnchorDigest, CausalObservationAnchorError,
        CausalObservationAnchorErrorKind, CausalObservationEvidenceIdentity,
        CausalObservationMissingReferencePosture, CausalObservationOutcome,
        CausalObservationTargetHandle, CausalResultShapeContextHandle, DeniedCausalInspection,
        DeniedQueryCausalInspectionArtifact, QueryCausalEvidenceReferenceArtifact,
        QueryCausalInspectionArtifact, QueryCausalTemporalAsyncExplanation,
        QueryCausalTemporalAsyncExplanationKind, QueryObservationReceipt,
        QueryObservationReceiptFamily,
    };
}

/// Internal materialization contract validator for Execution's court door.
/// Never re-exported on public execution facades.
pub mod materialization_contract {
    pub use crate::causal_inspection::materialization::contract::validate_materialization_contract;
}
