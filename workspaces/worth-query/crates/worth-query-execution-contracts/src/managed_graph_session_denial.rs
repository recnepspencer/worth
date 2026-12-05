#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum WorthQueryManagedGraphWorkSessionStartDenial {
    PlanAffinityMismatch,
    BasisBranchMismatch,
    IdentityExhausted,
    ManagedRunIdentityExhausted,
}

worth_query_admission::query_denial_report!(WorthQueryManagedGraphWorkSessionStartDenial, denial => {
    use worth_query_admission::query_denial_description as description;
    match denial {
        Self::PlanAffinityMismatch => description!(
            "query.runtime.managed_graph_work_session_start.plan_affinity_mismatch",
            Conflict,
            "Managed graph work session start: plan affinity mismatch.",
        ),
        Self::BasisBranchMismatch => description!(
            "query.runtime.managed_graph_work_session_start.basis_branch_mismatch",
            Conflict,
            "Managed graph work session start: basis branch mismatch.",
        ),
        Self::IdentityExhausted => description!(
            "query.runtime.managed_graph_work_session_start.identity_exhausted",
            Exhausted,
            "Managed graph work session start: identity exhausted.",
        ),
        Self::ManagedRunIdentityExhausted => description!(
            "query.runtime.managed_graph_work_session_start.managed_run_identity_exhausted",
            Exhausted,
            "Managed graph work session start: managed run identity exhausted.",
        ),
    }
});

impl std::error::Error for WorthQueryManagedGraphWorkSessionStartDenial {
    fn source(&self) -> Option<&(dyn std::error::Error + 'static)> {
        None
    }
}
