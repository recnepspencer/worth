use super::*;

worth_query_admission::query_denial_report!(WorthQueryInvariantExecutionFailure, denial => {
    use WorthQueryInvariantExecutionDenialKind as Kind;
    use worth_query_admission::query_denial_description as describe;

    if let Some(NativeDenial::HeadCellBranchIdentity(cause)) = &denial.native {
        return describe!("query.runtime.invariant_execution", from cause, "Head-cell branch identity lookup failed during the invariant check.");
    }
    match &denial.kind {
        Kind::ExecutionDenied(cause) =>
            describe!("query.runtime.invariant_execution", from cause, "The execution owner refused invariant validation."),
        Kind::ExecutionControlStopped(cause) =>
            describe!("query.runtime.invariant_execution", from cause, "Invariant validation was interrupted."),
        Kind::ProducerRequirementNotAdmitted(cause) =>
            describe!("query.runtime.invariant_execution", from cause, "The producer invariant requirement was refused."),
        _ if denial.posture == WorthQueryInvariantExecutionFailurePosture::Exhausted =>
            describe!("query.runtime.invariant_execution", Exhausted, "The invariant check exceeded a resource limit."),
        _ => describe!("query.runtime.invariant_execution", Invariant, "Invariant execution failed."),
    }
});

impl std::error::Error for WorthQueryInvariantExecutionFailure {
    fn source(&self) -> Option<&(dyn std::error::Error + 'static)> {
        self.native
            .as_ref()
            .map(|cause| cause as &(dyn std::error::Error + 'static))
    }
}
