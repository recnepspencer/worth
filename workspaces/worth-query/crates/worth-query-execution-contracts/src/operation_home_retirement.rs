//! Operation-local retirement observations never certify Native or physical Home close.

#[derive(Debug)]
pub enum WorthQueryOperationHomeRetirementDenial {
    Busy,
    Unsupported,
    Execution(worth_execution::WorkCeilingDenial),
}

#[derive(Debug, Clone, Copy, Eq, PartialEq)]
pub enum WorthQueryOperationHomeRetirementProgress {
    Advanced,
    Complete,
}

worth_query_admission::query_denial_report!(WorthQueryOperationHomeRetirementDenial, denial => {
    use worth_query_admission::query_denial_description as description;
    match denial {
        Self::Busy => description!(
            "query.contracts.operation_home_retirement.busy",
            Conflict,
            "Operation home retirement: busy.",
        ),
        Self::Unsupported => description!(
            "query.contracts.operation_home_retirement.unsupported",
            InvalidInput,
            "Operation home retirement: unsupported.",
        ),
        Self::Execution(cause) => description!(
            "query.contracts.operation_home_retirement.execution",
            from cause,
            "Operation home retirement: execution.",
        ),
    }
});

impl std::error::Error for WorthQueryOperationHomeRetirementDenial {
    fn source(&self) -> Option<&(dyn std::error::Error + 'static)> {
        match self {
            Self::Execution(cause) => Some(cause),
            Self::Busy | Self::Unsupported => None,
        }
    }
}
