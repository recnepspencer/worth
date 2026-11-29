use super::*;

worth_query_admission::query_denial_report!(CausalObservationAnchorError, _denial => worth_query_admission::query_denial_description!("query.diagnostics.causal_observation_anchor", InvalidInput, "Causal observation anchor denied."));

impl std::error::Error for CausalObservationAnchorError {
    fn source(&self) -> Option<&(dyn std::error::Error + 'static)> {
        None
    }
}
