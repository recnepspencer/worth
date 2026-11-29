#[derive(Clone, Debug, Eq, PartialEq)]
pub enum WorthQueryProductActivationDenial {
    CapacityExhausted,
    AllocationRejected(std::collections::TryReserveError),
    UnknownProductBranch,
    RegistryUnavailable,
    GateUnavailable,
    PublicationInProgress,
    ProgramSupportUnavailable,
}

/// Compact activation category for consumers that classify a refusal.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum WorthQueryProductActivationRefusalKind {
    CapacityExhausted,
    AllocationRejected,
    UnknownProductBranch,
    RegistryUnavailable,
    GateUnavailable,
    PublicationInProgress,
    ProgramSupportUnavailable,
}

impl WorthQueryProductActivationDenial {
    pub const fn kind(&self) -> WorthQueryProductActivationRefusalKind {
        use WorthQueryProductActivationRefusalKind as Kind;
        match self {
            Self::CapacityExhausted => Kind::CapacityExhausted,
            Self::AllocationRejected(_) => Kind::AllocationRejected,
            Self::UnknownProductBranch => Kind::UnknownProductBranch,
            Self::RegistryUnavailable => Kind::RegistryUnavailable,
            Self::GateUnavailable => Kind::GateUnavailable,
            Self::PublicationInProgress => Kind::PublicationInProgress,
            Self::ProgramSupportUnavailable => Kind::ProgramSupportUnavailable,
        }
    }
}

worth_query_admission::query_denial_report!(
    WorthQueryProductActivationDenial,
    denial => denial.kind().report_description()
);

worth_query_admission::query_denial_report!(WorthQueryProductActivationRefusalKind, denial => {
    use worth_execution::report::{Disposition, RetryHint};
    use worth_query_admission::query_denial_description as description;
    match denial {
        Self::CapacityExhausted => description!(
            "query.contracts.product_activation.capacity_exhausted",
            Exhausted,
            "Product activation: capacity exhausted.",
        ),
        Self::AllocationRejected => description!(
            "query.contracts.product_activation.allocation_rejected",
            Exhausted,
            "Product activation: allocation rejected.",
        ),
        Self::UnknownProductBranch => description!(
            "query.contracts.product_activation.unknown_product_branch",
            NotFound,
            "Product activation: unknown product branch.",
        ),
        Self::RegistryUnavailable => description!(
            "query.contracts.product_activation.registry_unavailable",
            Unavailable,
            "Product activation: registry unavailable.",
        ),
        Self::GateUnavailable => description!(
            "query.contracts.product_activation.gate_unavailable",
            Unavailable,
            "Product activation: gate unavailable.",
        ),
        Self::PublicationInProgress => description!(
            "query.contracts.product_activation.publication_in_progress",
            Conflict,
            "Product activation: publication in progress.",
        ).with_disposition(Disposition::Retry(RetryHint::AfterBackoff)),
        Self::ProgramSupportUnavailable => description!(
            "query.contracts.product_activation.program_support_unavailable",
            Unavailable,
            "Product activation: program support unavailable.",
        ),
    }
});

impl std::error::Error for WorthQueryProductActivationDenial {
    fn source(&self) -> Option<&(dyn std::error::Error + 'static)> {
        match self {
            Self::AllocationRejected(cause) => Some(cause),
            Self::CapacityExhausted
            | Self::UnknownProductBranch
            | Self::RegistryUnavailable
            | Self::GateUnavailable
            | Self::PublicationInProgress
            | Self::ProgramSupportUnavailable => None,
        }
    }
}

impl std::error::Error for WorthQueryProductActivationRefusalKind {
    fn source(&self) -> Option<&(dyn std::error::Error + 'static)> {
        None
    }
}
