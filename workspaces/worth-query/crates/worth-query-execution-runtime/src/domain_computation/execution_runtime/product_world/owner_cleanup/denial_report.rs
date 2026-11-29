use super::*;

worth_query_admission::query_denial_report!(WorthQueryProductBranchOwnerCleanupDenial, denial => {
    use worth_query_admission::query_denial_description as description;
    match denial {
        Self::Execution(cause) => description!(
            "query.runtime.product_branch_owner_cleanup.execution",
            from cause,
            "Product branch owner cleanup: execution.",
        ),
        Self::CleanupUnavailable => description!(
            "query.runtime.product_branch_owner_cleanup.cleanup_unavailable",
            Unavailable,
            "Product branch owner cleanup: cleanup unavailable.",
        ),
        Self::CleanupBusy => description!(
            "query.runtime.product_branch_owner_cleanup.cleanup_busy",
            Conflict,
            "Product branch owner cleanup: cleanup busy.",
        ),
        Self::WorldHistoryUnavailable => description!(
            "query.runtime.product_branch_owner_cleanup.world_history_unavailable",
            Unavailable,
            "Product branch owner cleanup: world history unavailable.",
        ),
        Self::WorldHistoryStillRetained => description!(
            "query.runtime.product_branch_owner_cleanup.world_history_still_retained",
            InvalidInput,
            "Product branch owner cleanup: world history still retained.",
        ),
        Self::RelationalOwnerDenied => description!(
            "query.runtime.product_branch_owner_cleanup.relational_owner_denied",
            InvalidInput,
            "Product branch owner cleanup: relational owner denied.",
        ),
        Self::RelationalOperationsStillActive => description!(
            "query.runtime.product_branch_owner_cleanup.relational_operations_still_active",
            InvalidInput,
            "Product branch owner cleanup: relational operations still active.",
        ),
        Self::RelationalDurabilityUnresolved => description!(
            "query.runtime.product_branch_owner_cleanup.relational_durability_unresolved",
            Indeterminate,
            "Product branch owner cleanup: relational durability unresolved.",
        ),
        Self::SignalObservation(_) => description!(
            "query.runtime.product_branch_owner_cleanup.signal_observation",
            Unavailable,
            "Signal refused the branch observation needed for cleanup.",
        ),
        Self::SignalOwnerDenied => description!(
            "query.runtime.product_branch_owner_cleanup.signal_owner_denied",
            InvalidInput,
            "Product branch owner cleanup: signal owner denied.",
        ),
        Self::DurableSignalRetirementRequired => description!(
            "query.runtime.product_branch_owner_cleanup.durable_signal_retirement_required",
            InvalidInput,
            "Product branch owner cleanup: durable signal retirement required.",
        ),
    }
});

impl std::error::Error for WorthQueryProductBranchOwnerCleanupDenial {
    fn source(&self) -> Option<&(dyn std::error::Error + 'static)> {
        match self {
            Self::Execution(cause) => Some(cause),
            Self::CleanupUnavailable
            | Self::CleanupBusy
            | Self::WorldHistoryUnavailable
            | Self::WorldHistoryStillRetained
            | Self::RelationalOwnerDenied
            | Self::RelationalOperationsStillActive
            | Self::RelationalDurabilityUnresolved
            | Self::SignalObservation(_)
            | Self::SignalOwnerDenied
            | Self::DurableSignalRetirementRequired => None,
        }
    }
}

worth_query_admission::query_denial_report!(WorthQueryProductBranchOwnerCleanupFailure, denial => worth_query_admission::query_denial_description!("query.runtime.product_branch_owner_cleanup", from &denial.denial, "Product branch owner cleanup failed."));

impl std::error::Error for WorthQueryProductBranchOwnerCleanupFailure {
    fn source(&self) -> Option<&(dyn std::error::Error + 'static)> {
        Some(&self.denial)
    }
}
