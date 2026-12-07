use super::*;

worth_query_admission::query_denial_report!(WorthQueryProductBranchRecoveryDenial, denial => {
    use worth_query_admission::query_denial_description as description;
    match denial {
        Self::ForeignPhase => description!(
            "query.runtime.product_branch_recovery.foreign_phase",
            Conflict,
            "Product branch recovery: foreign phase.",
        ),
        Self::OriginalSourceUnavailable => description!(
            "query.runtime.product_branch_recovery.original_source_unavailable",
            Unavailable,
            "Product branch recovery: original source unavailable.",
        ),
        Self::OriginalSourceMismatch => description!(
            "query.runtime.product_branch_recovery.original_source_mismatch",
            Conflict,
            "Product branch recovery: original source mismatch.",
        ),
        Self::HomeProgramTransitionRequired => description!(
            "query.runtime.product_branch_recovery.home_program_transition_required",
            InvalidInput,
            "Product branch recovery: home program transition required.",
        ),
        Self::StaleIncarnation => description!(
            "query.runtime.product_branch_recovery.stale_incarnation",
            Conflict,
            "Product branch recovery: stale incarnation.",
        ),
        Self::ReopenRequired => description!(
            "query.runtime.product_branch_recovery.reopen_required",
            InvalidInput,
            "Product branch recovery: reopen required.",
        ),
        Self::RecoveredCustodyRequired => description!(
            "query.runtime.product_branch_recovery.recovered_custody_required",
            InvalidInput,
            "Product branch recovery: recovered custody required.",
        ),
        Self::Execution(cause) => description!(
            "query.runtime.product_branch_recovery.execution",
            from cause,
            "Product branch recovery: execution.",
        ),
        Self::OwnerUnavailable => description!(
            "query.runtime.product_branch_recovery.owner_unavailable",
            Unavailable,
            "Product branch recovery: owner unavailable.",
        ),
        Self::ForeignRecovery => description!(
            "query.runtime.product_branch_recovery.foreign_recovery",
            Conflict,
            "Product branch recovery: foreign recovery.",
        ),
        Self::Missing => description!(
            "query.runtime.product_branch_recovery.missing",
            NotFound,
            "Product branch recovery: missing.",
        ),
        Self::Busy => description!("query.runtime.product_branch_recovery.busy", Conflict, "Product branch recovery: busy."),
        Self::TooYoung => description!(
            "query.runtime.product_branch_recovery.too_young",
            Conflict,
            "Product branch recovery: too young.",
        ),
        Self::ClockRegressed => description!(
            "query.runtime.product_branch_recovery.clock_regressed",
            Defect,
            "Product branch recovery: clock regressed.",
        ),
        Self::CallerCapabilityLive => description!(
            "query.runtime.product_branch_recovery.caller_capability_live",
            Authorization,
            "Product branch recovery: caller capability live.",
        ),
        Self::SettlementRequired => description!(
            "query.runtime.product_branch_recovery.settlement_required",
            InvalidInput,
            "Product branch recovery: settlement required.",
        ),
        Self::SettlementEvidenceUnavailable => description!(
            "query.runtime.product_branch_recovery.settlement_evidence_unavailable",
            Unavailable,
            "Product branch recovery: settlement evidence unavailable.",
        ),
        Self::CleanupCapacityExhausted => description!(
            "query.runtime.product_branch_recovery.cleanup_capacity_exhausted",
            Exhausted,
            "Product branch recovery: cleanup capacity exhausted.",
        ),
        Self::NotBranchCreation => description!(
            "query.runtime.product_branch_recovery.not_branch_creation",
            InvalidInput,
            "Product branch recovery: not branch creation.",
        ),
        Self::CrossBranchRefused => description!(
            "query.runtime.product_branch_recovery.cross_branch_refused",
            Conflict,
            "Product branch recovery: a cross-branch invariant refused the fork.",
        ),
    }
});

impl std::error::Error for WorthQueryProductBranchRecoveryDenial {
    fn source(&self) -> Option<&(dyn std::error::Error + 'static)> {
        match self {
            Self::Execution(cause) => Some(cause),
            Self::ForeignPhase
            | Self::OriginalSourceUnavailable
            | Self::OriginalSourceMismatch
            | Self::HomeProgramTransitionRequired
            | Self::StaleIncarnation
            | Self::ReopenRequired
            | Self::RecoveredCustodyRequired
            | Self::OwnerUnavailable
            | Self::ForeignRecovery
            | Self::Missing
            | Self::Busy
            | Self::TooYoung
            | Self::ClockRegressed
            | Self::CallerCapabilityLive
            | Self::SettlementRequired
            | Self::SettlementEvidenceUnavailable
            | Self::CleanupCapacityExhausted
            | Self::NotBranchCreation
            | Self::CrossBranchRefused => None,
        }
    }
}

worth_query_admission::query_denial_report!(WorthQueryProductBranchCreationRecoveryFailure, denial => worth_query_admission::query_denial_description!("query.runtime.product_branch_creation_recovery", from &denial.denial, "Product branch creation recovery failed."));

impl std::error::Error for WorthQueryProductBranchCreationRecoveryFailure {
    fn source(&self) -> Option<&(dyn std::error::Error + 'static)> {
        Some(&self.denial)
    }
}

worth_query_admission::query_denial_report!(WorthQueryProductBranchCreationRecoveryReleaseFailure, denial => {
    use worth_query_admission::query_denial_description as description;
    match denial {
        Self::Recovery(cause) => description!(
            "query.runtime.product_branch_creation_recovery_release.recovery",
            from cause,
            "Product branch creation recovery release: recovery.",
        ),
        Self::OwnerCleanup(cause) => description!(
            "query.runtime.product_branch_creation_recovery_release.owner_cleanup",
            from cause,
            "Product branch creation recovery release: owner cleanup.",
        ),
    }
});

impl std::error::Error for WorthQueryProductBranchCreationRecoveryReleaseFailure {
    fn source(&self) -> Option<&(dyn std::error::Error + 'static)> {
        match self {
            Self::Recovery(cause) => Some(cause),
            Self::OwnerCleanup(cause) => Some(cause),
        }
    }
}
