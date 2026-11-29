use super::*;

worth_query_admission::query_denial_report!(CausalEvidenceReferenceResolutionDenial, _denial => worth_query_admission::query_denial_description!("query.diagnostics.causal_evidence_reference_resolution", InvalidInput, "Causal evidence reference resolution denied."));

impl std::error::Error for CausalEvidenceReferenceResolutionDenial {
    fn source(&self) -> Option<&(dyn std::error::Error + 'static)> {
        None
    }
}
