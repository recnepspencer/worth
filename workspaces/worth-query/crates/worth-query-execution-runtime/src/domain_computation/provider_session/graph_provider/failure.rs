#[derive(Clone, Debug, Eq, PartialEq)]
pub enum WorthQueryGraphCallBindingDenial {
    BoundOperationAuthorityMismatch,
    CommitKindRequiresCommitCall,
    ExecutionBasisMismatch,
    ForeignResourceAttempt,
}

impl WorthQueryGraphCallBindingDenial {
    pub fn detail(&self) -> &'static str {
        match self {
            Self::BoundOperationAuthorityMismatch => {
                "graph call is outside the exact bound operation authority"
            }
            Self::CommitKindRequiresCommitCall => {
                "commit admission requires the graph commit-call authority"
            }
            Self::ExecutionBasisMismatch => {
                "graph call snapshot does not match the running execution basis"
            }
            Self::ForeignResourceAttempt => {
                "execution resources were admitted for another provider session"
            }
        }
    }
}

#[derive(Clone, Debug, Eq, PartialEq)]
pub enum WorthQueryGraphReceiptAdmissionDenial {
    ForeignCall,
    MissingProjection,
    ProjectionAuthorityMismatch,
    UnexpectedProjection,
}

impl WorthQueryGraphReceiptAdmissionDenial {
    pub fn detail(&self) -> &'static str {
        match self {
            Self::ForeignCall => "graph provider returned a receipt minted for another Query call",
            Self::MissingProjection => {
                "graph projection call returned no execution-bound projection material"
            }
            Self::ProjectionAuthorityMismatch => {
                "graph projection product was sealed by another Query call"
            }
            Self::UnexpectedProjection => {
                "graph provider returned projection material for a non-projection call"
            }
        }
    }
}

#[derive(Clone, Eq, PartialEq)]
pub struct WorthQueryGraphProviderFailure {
    detail: std::sync::Arc<str>,
}

impl std::fmt::Debug for WorthQueryGraphProviderFailure {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("WorthQueryGraphProviderFailure")
            .finish_non_exhaustive()
    }
}

impl WorthQueryGraphProviderFailure {
    pub fn new(detail: impl Into<String>) -> Self {
        Self {
            detail: std::sync::Arc::from(detail.into()),
        }
    }

    pub fn detail(&self) -> &str {
        &self.detail
    }
}

worth_query_admission::query_denial_report!(WorthQueryGraphCallBindingDenial, denial => {
    use worth_query_admission::query_denial_description as description;
    match denial {
        Self::BoundOperationAuthorityMismatch => description!(
            "query.runtime.graph_call_binding.bound_operation_authority_mismatch",
            Conflict,
            "Graph call binding: bound operation authority mismatch.",
        ),
        Self::CommitKindRequiresCommitCall => description!(
            "query.runtime.graph_call_binding.commit_kind_requires_commit_call",
            InvalidInput,
            "Graph call binding: commit kind requires commit call.",
        ),
        Self::ExecutionBasisMismatch => description!(
            "query.runtime.graph_call_binding.execution_basis_mismatch",
            Conflict,
            "Graph call binding: execution basis mismatch.",
        ),
        Self::ForeignResourceAttempt => description!(
            "query.runtime.graph_call_binding.foreign_resource_attempt",
            Conflict,
            "Graph call binding: foreign resource attempt.",
        ),
    }
});

impl std::error::Error for WorthQueryGraphCallBindingDenial {
    fn source(&self) -> Option<&(dyn std::error::Error + 'static)> {
        None
    }
}

worth_query_admission::query_denial_report!(WorthQueryGraphReceiptAdmissionDenial, denial => {
    use worth_query_admission::query_denial_description as description;
    match denial {
        Self::ForeignCall => description!(
            "query.runtime.graph_receipt_admission.foreign_call",
            Conflict,
            "Graph receipt admission: foreign call.",
        ),
        Self::MissingProjection => description!(
            "query.runtime.graph_receipt_admission.missing_projection",
            NotFound,
            "Graph receipt admission: missing projection.",
        ),
        Self::ProjectionAuthorityMismatch => description!(
            "query.runtime.graph_receipt_admission.projection_authority_mismatch",
            Conflict,
            "Graph receipt admission: projection authority mismatch.",
        ),
        Self::UnexpectedProjection => description!(
            "query.runtime.graph_receipt_admission.unexpected_projection",
            InvalidInput,
            "Graph receipt admission: unexpected projection.",
        ),
    }
});

impl std::error::Error for WorthQueryGraphReceiptAdmissionDenial {
    fn source(&self) -> Option<&(dyn std::error::Error + 'static)> {
        None
    }
}

worth_query_admission::query_denial_report!(WorthQueryGraphProviderFailure, _denial => worth_query_admission::query_denial_description!("query.runtime.graph_provider", InvalidInput, "The graph provider rejected the requested work."));

impl std::error::Error for WorthQueryGraphProviderFailure {
    fn source(&self) -> Option<&(dyn std::error::Error + 'static)> {
        None
    }
}
