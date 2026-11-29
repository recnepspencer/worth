use super::super::super::{
    CausalBridgeReadmissionProof, CausalInspectionBoundaryEnvelopeCategory,
    CausalInspectionPerformanceEnvelope, CausalMaterializationReceipt,
    QueryCausalTemporalAsyncExplanation,
};
use super::super::built::BuiltBridgeBackedArtifact;
use super::QueryCausalEvidenceReferenceArtifact;
use crate::causal_inspection::admission_decision::CausalInspectionAdmissionSubject;
use crate::causal_inspection::identity::{
    CausalInspectionArtifactIdentity, CausalInspectionOutcomeIdentity,
};
use crate::causal_inspection::observation_identity::{
    CausalObservationReceiptIdentity, CausalResultShapeContextIdentity,
};
use crate::evidence_identity::WorthQueryEvidenceIdentity;

pub type AdmittedQueryCausalInspectionArtifact = BridgeBackedCausalArtifact<()>;
pub type AdvisoryQueryCausalInspectionArtifact = BridgeBackedCausalArtifact<String>;

#[derive(Clone, Debug, Eq, PartialEq)]
pub struct BridgeBackedCausalArtifact<Posture> {
    query_admission_identity: CausalInspectionOutcomeIdentity,
    query_observation_identity: CausalObservationReceiptIdentity,
    result_shape_context_identity: CausalResultShapeContextIdentity,
    temporal_async_explanation: QueryCausalTemporalAsyncExplanation,
    built: BuiltBridgeBackedArtifact,
    posture: Posture,
}

impl<Posture> BridgeBackedCausalArtifact<Posture> {
    pub(in crate::causal_inspection::materialization) fn new(
        identity: &CausalInspectionOutcomeIdentity,
        subject: &CausalInspectionAdmissionSubject,
        temporal_async_explanation: QueryCausalTemporalAsyncExplanation,
        built: BuiltBridgeBackedArtifact,
        posture: Posture,
    ) -> Self {
        Self {
            query_admission_identity: identity.clone(),
            query_observation_identity: subject.query_observation_identity().clone(),
            result_shape_context_identity: subject.result_shape_context_identity().clone(),
            temporal_async_explanation,
            built,
            posture,
        }
    }
}

impl AdmittedQueryCausalInspectionArtifact {
    pub fn query_admission_for_reporting(&self) -> &str {
        self.query_admission_identity.as_str()
    }

    pub fn query_admission_identity(&self) -> &CausalInspectionOutcomeIdentity {
        &self.query_admission_identity
    }
}

impl AdvisoryQueryCausalInspectionArtifact {
    pub fn query_advisory_for_reporting(&self) -> &str {
        self.query_admission_identity.as_str()
    }

    pub fn advisory_reason(&self) -> &str {
        &self.posture
    }
}

impl<Posture> BridgeBackedCausalArtifact<Posture> {
    pub fn query_observation_for_reporting(&self) -> &str {
        self.query_observation_identity.as_str()
    }

    pub(crate) fn query_observation_identity(&self) -> &CausalObservationReceiptIdentity {
        &self.query_observation_identity
    }

    pub fn result_shape_context_for_reporting(&self) -> &str {
        self.result_shape_context_identity.as_str()
    }

    pub fn evidence_references(&self) -> &[QueryCausalEvidenceReferenceArtifact] {
        &self.built.evidence_references
    }

    pub fn temporal_async_explanation(&self) -> &QueryCausalTemporalAsyncExplanation {
        &self.temporal_async_explanation
    }

    pub fn boundary_categories(&self) -> &[CausalInspectionBoundaryEnvelopeCategory] {
        &self.built.boundary_categories
    }

    pub fn bridge_envelope_for_reporting(&self) -> &str {
        self.built.bridge_envelope_identity.as_str()
    }

    pub fn bridge_envelope_identity(&self) -> &WorthQueryEvidenceIdentity {
        &self.built.bridge_envelope_identity
    }

    pub fn bridge_receipt_for_reporting(&self) -> &str {
        self.built.bridge_receipt_identity.as_str()
    }

    pub fn bridge_receipt_identity(&self) -> &WorthQueryEvidenceIdentity {
        &self.built.bridge_receipt_identity
    }

    pub fn performance(&self) -> &CausalInspectionPerformanceEnvelope {
        &self.built.performance
    }

    pub fn receipt(&self) -> &CausalMaterializationReceipt {
        &self.built.receipt
    }

    pub fn readmission_proof(&self) -> &CausalBridgeReadmissionProof {
        &self.built.readmission_proof
    }

    pub fn bridge_readmission_proof_for_reporting(&self) -> &str {
        self.built
            .readmission_proof
            .readmission_proof_for_reporting()
    }

    pub fn bridge_readmission_proof_identity(&self) -> &WorthQueryEvidenceIdentity {
        self.built.readmission_proof.readmission_proof_identity()
    }

    pub fn causal_identity_for_reporting(&self) -> &str {
        self.built.causal_identity.as_str()
    }

    pub fn causal_identity(&self) -> &CausalInspectionArtifactIdentity {
        &self.built.causal_identity
    }

    pub fn artifact_for_reporting(&self) -> &str {
        self.built.artifact_identity.as_str()
    }

    pub fn artifact_identity(&self) -> &CausalInspectionArtifactIdentity {
        &self.built.artifact_identity
    }
}
