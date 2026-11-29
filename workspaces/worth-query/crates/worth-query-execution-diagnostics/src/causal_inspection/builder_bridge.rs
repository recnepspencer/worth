use crate::causal_inspection::CausalInspectionConstructionStop;
use worth_runtime_bridge::facade::{
    BridgeCausalEnvelopeAssemblyRequest, BridgeCausalEnvelopeConstructionStop,
    BridgeCausalEvidenceFamily, BridgeCausalEvidenceOwner, BridgeCausalEvidenceReference,
    BridgeCausalEvidenceReferenceIdentity, BridgeCausalInspectionAdmissionSummary, RuntimeBridge,
};

use crate::evidence_identity::WorthQueryEvidenceIdentity;

use super::admission::CausalInspectionProofFlow;
use super::builder::CausalInspectionPlan;
use super::materialization::{
    bridge_admission_summary, materialize_denied_causal_inspection, BridgeBackedInspection,
    QueryCausalInspectionArtifact,
};
use super::observation_identity::CausalEvidenceReferenceDigest;
use super::reference::CausalEvidenceReference;

impl CausalInspectionPlan {
    pub fn materialize_with_bridge(
        &self,
        bridge: &RuntimeBridge,
    ) -> Result<QueryCausalInspectionArtifact, CausalInspectionConstructionStop> {
        let inspection = match &self.admission {
            CausalInspectionProofFlow::Denied(inspection) => {
                return Ok(materialize_denied_causal_inspection(
                    inspection,
                    None,
                    self.redaction_policy,
                    self.materialization_policy,
                )?);
            }
            CausalInspectionProofFlow::Admitted(inspection) => {
                BridgeBackedInspection::Admitted(inspection)
            }
            CausalInspectionProofFlow::Advisory(inspection) => {
                BridgeBackedInspection::Advisory(inspection)
            }
        };
        let subject = inspection.subject();
        let summary = bridge_admission_summary(
            inspection.summary_kind(),
            inspection.identity(),
            subject.anchor_identity(),
        )?;
        let request = bridge_request_from_summary(
            summary,
            subject.query_observation_evidence_identity(),
            self.reference_set.references(),
        )?;
        match bridge
            .diagnostics()
            .assemble_causal_explanation_envelope(request)
        {
            Ok(envelope) => inspection.materialize(
                &envelope,
                self.redaction_policy,
                self.materialization_policy,
            ),
            Err(BridgeCausalEnvelopeConstructionStop::Denied(denial)) => Ok(inspection
                .materialize_denial(&denial, self.redaction_policy, self.materialization_policy)?),
            Err(stop) => Err(CausalInspectionConstructionStop::Bridge(stop)),
        }
    }
}

fn bridge_request_from_summary(
    summary: BridgeCausalInspectionAdmissionSummary,
    query_observation_identity: &WorthQueryEvidenceIdentity,
    references: &[CausalEvidenceReference],
) -> Result<BridgeCausalEnvelopeAssemblyRequest, CausalInspectionConstructionStop> {
    let mut bridge_references = vec![BridgeCausalEvidenceReference::new(
        BridgeCausalEvidenceOwner::Query,
        BridgeCausalEvidenceFamily::QueryObservation,
        BridgeCausalEvidenceReferenceIdentity::query_observation(
            query_observation_identity.bridge_evidence_identity(),
        )
        .map_err(CausalInspectionConstructionStop::Bridge)?,
    )
    .map_err(CausalInspectionConstructionStop::Bridge)?];
    for reference in references {
        if let Some(family) = reference.family().bridge_family() {
            let owner = reference.owner();
            bridge_references.push(
                BridgeCausalEvidenceReference::new(
                    owner,
                    family,
                    bridge_reference_identity(owner, family, reference.reference_digest())?,
                )
                .map_err(CausalInspectionConstructionStop::Bridge)?,
            );
        }
    }
    BridgeCausalEnvelopeAssemblyRequest::from_query_admission(summary, bridge_references)
        .map_err(CausalInspectionConstructionStop::Bridge)
}

fn bridge_reference_identity(
    owner: BridgeCausalEvidenceOwner,
    family: BridgeCausalEvidenceFamily,
    reference_digest: &CausalEvidenceReferenceDigest,
) -> Result<BridgeCausalEvidenceReferenceIdentity, CausalInspectionConstructionStop> {
    let identity = match owner {
        BridgeCausalEvidenceOwner::Query => {
            BridgeCausalEvidenceReferenceIdentity::query_observation(
                reference_digest
                    .evidence_identity()
                    .bridge_evidence_identity(),
            )
        }
        BridgeCausalEvidenceOwner::RuntimeBridge => {
            BridgeCausalEvidenceReferenceIdentity::runtime_bridge(
                family,
                reference_digest.bridge_authority_evidence(),
            )
        }
        BridgeCausalEvidenceOwner::Relational => {
            BridgeCausalEvidenceReferenceIdentity::relational_authority(
                reference_digest.bridge_authority_evidence(),
            )
        }
        BridgeCausalEvidenceOwner::Signal => BridgeCausalEvidenceReferenceIdentity::signal(
            family,
            reference_digest.bridge_authority_evidence(),
        ),
    };
    identity.map_err(CausalInspectionConstructionStop::Bridge)
}
