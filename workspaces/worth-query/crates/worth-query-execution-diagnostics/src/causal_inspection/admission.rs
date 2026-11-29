use super::admission_decision::{
    CausalInspectionAdmissionDecision, CausalInspectionAdmissionDecisionKind,
    CausalInspectionAdmissionSubject, CausalInspectionAdvisoryKind, CausalInspectionViolationKind,
};
use super::admission_trace::{
    CausalDecisionTraceIndex, CausalDecisionTraceRow, CausalInspectionAdmissionCounters,
    CausalInspectionAdmissionReceipt,
};
use super::identity::{compose_causal_outcome_identity, CausalInspectionOutcomeIdentity};
use super::request::{
    CausalInspectionExplanationFamily, CausalInspectionRequest, CausalInspectionRichness,
};
use crate::evidence_identity::WorthQueryEvidenceIdentityDerivationDenial;

use std::marker::PhantomData;

#[derive(Clone, Debug, Eq, PartialEq)]
pub struct Admitted;
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct Advisory;
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct Denied;

pub type AdmittedCausalInspection = CausalInspectionAdmission<Admitted>;
pub type AdvisoryCausalInspection = CausalInspectionAdmission<Advisory>;
pub type DeniedCausalInspection = CausalInspectionAdmission<Denied>;

#[derive(Clone, Debug, Eq, PartialEq)]
pub struct CausalInspectionAdmission<Posture> {
    data: AdmissionData,
    posture: PhantomData<Posture>,
}

#[derive(Clone, Debug, Eq, PartialEq)]
struct AdmissionData {
    subject: CausalInspectionAdmissionSubject,
    decision: CausalInspectionAdmissionDecision,
    decision_trace: CausalDecisionTraceIndex,
    receipt: CausalInspectionAdmissionReceipt,
    counters: CausalInspectionAdmissionCounters,
    identity: CausalInspectionOutcomeIdentity,
}

impl<Posture> CausalInspectionAdmission<Posture> {
    fn new(data: AdmissionData) -> Self {
        Self {
            data,
            posture: PhantomData,
        }
    }

    pub fn subject(&self) -> &CausalInspectionAdmissionSubject {
        &self.data.subject
    }

    pub fn decision(&self) -> &CausalInspectionAdmissionDecision {
        &self.data.decision
    }

    pub fn decision_trace(&self) -> &CausalDecisionTraceIndex {
        &self.data.decision_trace
    }

    pub fn receipt(&self) -> &CausalInspectionAdmissionReceipt {
        &self.data.receipt
    }

    pub fn counters(&self) -> &CausalInspectionAdmissionCounters {
        &self.data.counters
    }

    pub fn inspection_for_reporting(&self) -> &str {
        self.data.identity.as_str()
    }
}

macro_rules! inspection_identity_accessors {
    ($posture:ty, $identity:ident, $digest:ident, $report:ident) => {
        impl CausalInspectionAdmission<$posture> {
            pub(super) fn $identity(&self) -> &CausalInspectionOutcomeIdentity {
                &self.data.identity
            }

            pub fn $digest(&self) -> &str {
                self.inspection_for_reporting()
            }

            pub fn $report(&self) -> &str {
                self.inspection_for_reporting()
            }
        }
    };
}

inspection_identity_accessors!(
    Admitted,
    admitted_inspection_identity,
    admitted_inspection_digest,
    admitted_inspection_for_reporting
);
inspection_identity_accessors!(
    Advisory,
    advisory_inspection_identity,
    advisory_inspection_digest,
    advisory_inspection_for_reporting
);
inspection_identity_accessors!(
    Denied,
    denied_inspection_identity,
    denied_inspection_digest,
    denied_inspection_for_reporting
);

#[derive(Clone, Debug, Eq, PartialEq)]
pub enum CausalInspectionProofFlow {
    Admitted(AdmittedCausalInspection),
    Advisory(AdvisoryCausalInspection),
    Denied(DeniedCausalInspection),
}

impl CausalInspectionProofFlow {
    pub fn counters(&self) -> &CausalInspectionAdmissionCounters {
        match self {
            Self::Admitted(inspection) => inspection.counters(),
            Self::Advisory(inspection) => inspection.counters(),
            Self::Denied(inspection) => inspection.counters(),
        }
    }

    pub fn decision_trace(&self) -> &CausalDecisionTraceIndex {
        match self {
            Self::Admitted(inspection) => inspection.decision_trace(),
            Self::Advisory(inspection) => inspection.decision_trace(),
            Self::Denied(inspection) => inspection.decision_trace(),
        }
    }
}

pub fn admit_causal_inspection(
    request: CausalInspectionRequest,
) -> Result<CausalInspectionProofFlow, WorthQueryEvidenceIdentityDerivationDenial> {
    let subject = CausalInspectionAdmissionSubject::from_request(&request)?;
    let decision = admission_decision(&request)?;
    let trace = decision_trace(&request, &decision)?;
    let counters = CausalInspectionAdmissionCounters::new(decision.kind(), &trace)?;
    let receipt = CausalInspectionAdmissionReceipt::new(&subject, &decision, &trace, &counters)?;
    let kind = decision.kind();
    let data = AdmissionData {
        identity: inspection_digest(kind, &subject, &decision, &trace, &receipt)?,
        subject,
        decision,
        decision_trace: trace,
        receipt,
        counters,
    };
    Ok(match kind {
        CausalInspectionAdmissionDecisionKind::Success => {
            CausalInspectionProofFlow::Admitted(AdmittedCausalInspection::new(data))
        }
        CausalInspectionAdmissionDecisionKind::Advisory => {
            CausalInspectionProofFlow::Advisory(AdvisoryCausalInspection::new(data))
        }
        CausalInspectionAdmissionDecisionKind::Violation => {
            CausalInspectionProofFlow::Denied(DeniedCausalInspection::new(data))
        }
    })
}

fn admission_decision(
    request: &CausalInspectionRequest,
) -> Result<CausalInspectionAdmissionDecision, WorthQueryEvidenceIdentityDerivationDenial> {
    Ok(match request.explanation_family() {
        CausalInspectionExplanationFamily::CrossRuntimeCausalExplanation => {
            if request.requested_richness() == CausalInspectionRichness::MaterializedDetail {
                CausalInspectionAdmissionDecision::advisory(
                    request,
                    CausalInspectionAdvisoryKind::MaterializedDetailDeferredUntilBridgeEnvelope,
                )?
            } else {
                CausalInspectionAdmissionDecision::success(request)?
            }
        }
        CausalInspectionExplanationFamily::DurableCausalArchive
        | CausalInspectionExplanationFamily::StoreBackedReplayReconstruction => {
            CausalInspectionAdmissionDecision::violation(
                request,
                CausalInspectionViolationKind::UnsupportedExplanationFamily,
            )?
        }
    })
}

fn decision_trace(
    request: &CausalInspectionRequest,
    decision: &CausalInspectionAdmissionDecision,
) -> Result<CausalDecisionTraceIndex, WorthQueryEvidenceIdentityDerivationDenial> {
    let explanation_decision = if decision.violation_kind().is_some() {
        CausalInspectionAdmissionDecisionKind::Violation
    } else {
        CausalInspectionAdmissionDecisionKind::Success
    };
    let richness_decision = if decision.advisory_kind().is_some() {
        CausalInspectionAdmissionDecisionKind::Advisory
    } else {
        explanation_decision
    };
    let family_reason = if decision.violation_kind().is_some() {
        "unsupported explanation family remains later-milestone debt"
    } else {
        "cross-runtime causal explanation is the supported Query inspection family"
    };
    let richness_reason =
        if request.requested_richness() == CausalInspectionRichness::MaterializedDetail {
            "materialized detail is narrowed until bridge envelope admission"
        } else {
            "reference-only inspection does not require bridge envelope materialization"
        };
    CausalDecisionTraceIndex::new(vec![
        CausalDecisionTraceRow::new(
            "explanation_family",
            request.explanation_family().as_str(),
            explanation_decision,
            "query_inspection_admission",
            family_reason,
        )?,
        CausalDecisionTraceRow::new(
            "richness_policy",
            request.requested_richness().as_str(),
            richness_decision,
            "query_redaction_posture",
            richness_reason,
        )?,
        CausalDecisionTraceRow::new(
            "evidence_family_scope",
            "resolved_reference_set",
            decision.kind(),
            "query_evidence_reference_set",
            "requested evidence families are bounded by Phase 2 reference proof",
        )?,
    ])
}

fn inspection_digest(
    kind: CausalInspectionAdmissionDecisionKind,
    subject: &CausalInspectionAdmissionSubject,
    decision: &CausalInspectionAdmissionDecision,
    trace: &CausalDecisionTraceIndex,
    receipt: &CausalInspectionAdmissionReceipt,
) -> Result<CausalInspectionOutcomeIdentity, WorthQueryEvidenceIdentityDerivationDenial> {
    compose_causal_outcome_identity(
        kind,
        subject.subject_identity(),
        decision.decision_identity(),
        trace.trace_identity(),
        receipt.receipt_identity(),
    )
}
