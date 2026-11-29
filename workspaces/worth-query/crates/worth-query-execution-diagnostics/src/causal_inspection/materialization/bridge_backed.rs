use super::super::admission_decision::CausalInspectionAdmissionSubject;
use super::super::identity::CausalInspectionOutcomeIdentity;
use super::super::observation_identity::CausalObservationAnchorDigest;
use super::*;

#[derive(Clone, Copy)]
pub(in crate::causal_inspection) enum BridgeBackedInspection<'a> {
    Admitted(&'a AdmittedCausalInspection),
    Advisory(&'a AdvisoryCausalInspection),
}

impl<'a> BridgeBackedInspection<'a> {
    pub(in crate::causal_inspection) fn subject(self) -> &'a CausalInspectionAdmissionSubject {
        match self {
            Self::Admitted(inspection) => inspection.subject(),
            Self::Advisory(inspection) => inspection.subject(),
        }
    }

    pub(in crate::causal_inspection) fn identity(self) -> &'a CausalInspectionOutcomeIdentity {
        match self {
            Self::Admitted(inspection) => inspection.admitted_inspection_identity(),
            Self::Advisory(inspection) => inspection.advisory_inspection_identity(),
        }
    }

    pub(in crate::causal_inspection) fn summary_kind(
        self,
    ) -> BridgeCausalInspectionAdmissionSummaryKind {
        match self {
            Self::Admitted(_) => BridgeCausalInspectionAdmissionSummaryKind::Admitted,
            Self::Advisory(_) => BridgeCausalInspectionAdmissionSummaryKind::Advisory,
        }
    }

    pub(in crate::causal_inspection) fn materialize(
        self,
        envelope: &BridgeCausalExplanationEnvelope,
        redaction: CausalInspectionRedactionPolicy,
        policy: CausalInspectionMaterializationPolicy,
    ) -> Result<QueryCausalInspectionArtifact, CausalInspectionConstructionStop> {
        let subject = self.subject();
        let identity = self.identity();
        let proof = validate_bridge_summary(
            identity,
            subject.anchor_identity(),
            self.summary_kind(),
            envelope,
        )?;
        contract::validate_materialization_contract(
            subject.query_observation_evidence_identity(),
            subject.requested_evidence_families(),
            envelope,
            policy,
        )?;
        let advisory_reason = match self {
            Self::Admitted(_) => None,
            Self::Advisory(inspection) => Some(
                inspection
                    .decision()
                    .advisory_kind()
                    .map_or("advisory", |kind| kind.as_str()),
            ),
        };
        let kind = match self {
            Self::Admitted(_) => CausalInspectionArtifactKind::Admitted,
            Self::Advisory(_) => CausalInspectionArtifactKind::Advisory,
        };
        let built = build_bridge_backed_artifact(
            kind,
            identity,
            subject.query_observation_evidence_identity(),
            advisory_reason,
            envelope,
            &proof,
            redaction,
            policy,
        )?;
        let explanation = QueryCausalTemporalAsyncExplanation::project(
            subject.inspection_reason(),
            subject.observation_outcome(),
            subject.resolved_evidence_families(),
            None,
        )?;
        Ok(match advisory_reason {
            None => {
                QueryCausalInspectionArtifact::Admitted(artifacts::BridgeBackedCausalArtifact::new(
                    identity,
                    subject,
                    explanation,
                    built,
                    (),
                ))
            }
            Some(reason) => {
                QueryCausalInspectionArtifact::Advisory(artifacts::BridgeBackedCausalArtifact::new(
                    identity,
                    subject,
                    explanation,
                    built,
                    reason.to_owned(),
                ))
            }
        })
    }
}

pub(in crate::causal_inspection) fn bridge_admission_summary(
    kind: BridgeCausalInspectionAdmissionSummaryKind,
    identity: &CausalInspectionOutcomeIdentity,
    anchor: &CausalObservationAnchorDigest,
) -> Result<BridgeCausalInspectionAdmissionSummary, CausalInspectionConstructionStop> {
    let identity = identity.evidence_identity().bridge_evidence_identity();
    let anchor = anchor.evidence_identity().bridge_evidence_identity();
    match kind {
        BridgeCausalInspectionAdmissionSummaryKind::Admitted => {
            BridgeCausalInspectionAdmissionSummary::admitted(identity, anchor)
        }
        BridgeCausalInspectionAdmissionSummaryKind::Advisory => {
            BridgeCausalInspectionAdmissionSummary::advisory(identity, anchor)
        }
    }
    .map_err(CausalInspectionConstructionStop::Bridge)
}
