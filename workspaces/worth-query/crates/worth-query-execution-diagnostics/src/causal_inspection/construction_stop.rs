use super::{
    CausalEvidenceReferenceIndexError, CausalInspectionMaterializationError,
    CausalInspectionRequestError, CausalObservationAnchorError,
};
use crate::evidence_identity::WorthQueryEvidenceIdentityDerivationDenial;

/// Construction preserves a digest refusal even when it happens while building
/// another diagnostic failure. No partially constructed identity is published.
#[derive(Clone, Debug, Eq, PartialEq)]
pub enum CausalInspectionConstructionStop {
    Digest(WorthQueryEvidenceIdentityDerivationDenial),
    Bridge(CausalInspectionBridgeConstructionDenial),
    Anchor(CausalObservationAnchorError),
    Request(CausalInspectionRequestError),
    ReferenceIndex(CausalEvidenceReferenceIndexError),
    Materialization(CausalInspectionMaterializationError),
}

impl From<WorthQueryEvidenceIdentityDerivationDenial> for CausalInspectionConstructionStop {
    fn from(cause: WorthQueryEvidenceIdentityDerivationDenial) -> Self {
        Self::Digest(cause)
    }
}
impl From<CausalObservationAnchorError> for CausalInspectionConstructionStop {
    fn from(cause: CausalObservationAnchorError) -> Self {
        Self::Anchor(cause)
    }
}
impl From<CausalInspectionRequestError> for CausalInspectionConstructionStop {
    fn from(cause: CausalInspectionRequestError) -> Self {
        Self::Request(cause)
    }
}
impl From<CausalEvidenceReferenceIndexError> for CausalInspectionConstructionStop {
    fn from(cause: CausalEvidenceReferenceIndexError) -> Self {
        Self::ReferenceIndex(cause)
    }
}
impl From<CausalInspectionMaterializationError> for CausalInspectionConstructionStop {
    fn from(cause: CausalInspectionMaterializationError) -> Self {
        Self::Materialization(cause)
    }
}

worth_query_admission::query_denial_report!(CausalInspectionConstructionStop, denial => {
    use worth_query_admission::query_denial_description as description;
    match denial {
        Self::Digest(cause) => description!(
            "query.diagnostics.causal_inspection_construction.digest",
            from cause,
            "Causal inspection construction: digest.",
        ),
        Self::Bridge(cause) => description!(
            "query.diagnostics.causal_inspection_construction.bridge",
            from cause,
            "Causal inspection construction: bridge.",
        ),
        Self::Anchor(cause) => description!(
            "query.diagnostics.causal_inspection_construction.anchor",
            from cause,
            "Causal inspection construction: anchor.",
        ),
        Self::Request(cause) => description!(
            "query.diagnostics.causal_inspection_construction.request",
            from cause,
            "Causal inspection construction: request.",
        ),
        Self::ReferenceIndex(cause) => description!(
            "query.diagnostics.causal_inspection_construction.reference_index",
            from cause,
            "Causal inspection construction: reference index.",
        ),
        Self::Materialization(cause) => description!(
            "query.diagnostics.causal_inspection_construction.materialization",
            from cause,
            "Causal inspection construction: materialization.",
        ),
    }
});

impl std::error::Error for CausalInspectionConstructionStop {
    fn source(&self) -> Option<&(dyn std::error::Error + 'static)> {
        match self {
            Self::Digest(cause) => Some(cause),
            Self::Anchor(cause) => Some(cause),
            Self::Request(cause) => Some(cause),
            Self::ReferenceIndex(cause) => Some(cause),
            Self::Materialization(cause) => Some(cause),
            Self::Bridge(cause) => Some(cause),
        }
    }
}

/// Original Bridge construction stop, represented as an Error at Query's inspection boundary.
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct CausalInspectionBridgeConstructionDenial(
    worth_runtime_bridge::facade::BridgeCausalEnvelopeConstructionStop,
);

impl CausalInspectionBridgeConstructionDenial {
    pub fn bridge_stop(
        &self,
    ) -> &worth_runtime_bridge::facade::BridgeCausalEnvelopeConstructionStop {
        &self.0
    }
}

impl From<worth_runtime_bridge::facade::BridgeCausalEnvelopeConstructionStop>
    for CausalInspectionConstructionStop
{
    fn from(cause: worth_runtime_bridge::facade::BridgeCausalEnvelopeConstructionStop) -> Self {
        Self::Bridge(CausalInspectionBridgeConstructionDenial(cause))
    }
}

worth_query_admission::query_denial_report!(
    CausalInspectionBridgeConstructionDenial, denial => {
        use worth_query_admission::query_denial_description as describe;
        use worth_runtime_bridge::facade::BridgeCausalEnvelopeConstructionStop as Stop;
        match denial.bridge_stop() {
            Stop::Digest(_) => describe!("query.diagnostics.bridge_construction.digest", Unavailable, "The Bridge refused causal digest construction."),
            Stop::Denied(_) => describe!("query.diagnostics.bridge_construction.envelope", InvalidInput, "The Bridge refused the causal envelope."),
        }
    }
);

impl std::error::Error for CausalInspectionBridgeConstructionDenial {
    fn source(&self) -> Option<&(dyn std::error::Error + 'static)> {
        match self.bridge_stop() {
            worth_runtime_bridge::facade::BridgeCausalEnvelopeConstructionStop::Digest(refusal) => {
                Some(&refusal.cause)
            }
            worth_runtime_bridge::facade::BridgeCausalEnvelopeConstructionStop::Denied(_) => None,
        }
    }
}
