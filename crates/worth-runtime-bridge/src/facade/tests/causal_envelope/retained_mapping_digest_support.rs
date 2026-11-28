use crate::diagnostics::causal_envelope::retained_mapping::digest_basis::{
    compose_retained_causal_mapping_evidence_identity, retained_mapping_evidence_part,
    RetainedCausalMappingDigestArtifact, RetainedCausalMappingIdentityPart,
};
use crate::identity::BridgeIdentityEvidence;

#[derive(Clone, Copy, Debug)]
pub(super) enum ExpectedRetainedCausalDigestArtifact {
    HistoricalEvaluationRecord,
    RouteRecord,
}

impl From<ExpectedRetainedCausalDigestArtifact> for RetainedCausalMappingDigestArtifact {
    fn from(value: ExpectedRetainedCausalDigestArtifact) -> Self {
        match value {
            ExpectedRetainedCausalDigestArtifact::HistoricalEvaluationRecord => {
                Self::HistoricalEvaluationRecord
            }
            ExpectedRetainedCausalDigestArtifact::RouteRecord => Self::RouteRecord,
        }
    }
}

pub(super) fn expected_retained_causal_digest(
    artifact: ExpectedRetainedCausalDigestArtifact,
    parts: &[&str],
) -> String {
    let typed_parts = parts
        .iter()
        .map(|part| expected_bridge_identity_part(part))
        .collect::<Vec<_>>();
    compose_retained_causal_mapping_evidence_identity(artifact.into(), &typed_parts)
        .expect("bounded digest fixture")
        .as_str()
        .to_string()
}

fn expected_bridge_identity_part(part: &str) -> RetainedCausalMappingIdentityPart {
    retained_mapping_evidence_part(
        BridgeIdentityEvidence::from_bridge_owner_external_authority(part),
    )
}
