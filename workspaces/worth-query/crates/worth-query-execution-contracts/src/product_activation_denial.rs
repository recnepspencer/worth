#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum WorthQueryProductActivationDenial {
    CapacityExhausted,
    AllocationRejected,
    UnknownProductBranch,
    RegistryUnavailable,
    GateUnavailable,
    PublicationInProgress,
    ProgramSupportUnavailable,
}

worth_query_admission::query_denial_report!(WorthQueryProductActivationDenial, denial => {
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
            InvalidInput,
            "Product activation: publication in progress.",
        ),
        Self::ProgramSupportUnavailable => description!(
            "query.contracts.product_activation.program_support_unavailable",
            Unavailable,
            "Product activation: program support unavailable.",
        ),
    }
});

impl std::error::Error for WorthQueryProductActivationDenial {}
