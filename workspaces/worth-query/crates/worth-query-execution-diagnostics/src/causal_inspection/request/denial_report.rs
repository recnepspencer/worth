use super::*;

worth_query_admission::query_denial_report!(CausalInspectionRequestError, _denial => worth_query_admission::query_denial_description!("query.diagnostics.causal_inspection_request", InvalidInput, "Causal inspection request denied."));

impl std::error::Error for CausalInspectionRequestError {
    fn source(&self) -> Option<&(dyn std::error::Error + 'static)> {
        None
    }
}
