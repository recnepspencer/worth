mod bridge_backed;
mod built;
mod denied;

pub use bridge_backed::{
    AdmittedQueryCausalInspectionArtifact, AdvisoryQueryCausalInspectionArtifact,
    QueryCausalEvidenceReferenceArtifact, QueryCausalInspectionArtifact,
};
pub(in crate::causal_inspection::materialization) use built::BuiltBridgeBackedArtifact;
pub use denied::DeniedQueryCausalInspectionArtifact;

pub(in crate::causal_inspection::materialization) use bridge_backed::BridgeBackedCausalArtifact;
