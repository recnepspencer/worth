use super::*;

worth_query_admission::query_denial_report!(WorthQueryInvariantExecutionFailure, _denial => worth_query_admission::query_denial_description!("query.runtime.invariant_execution", Invariant, "Invariant execution failed."));

impl std::error::Error for WorthQueryInvariantExecutionFailure {
    fn source(&self) -> Option<&(dyn std::error::Error + 'static)> {
        self.native
            .as_ref()
            .map(|cause| cause as &(dyn std::error::Error + 'static))
    }
}
