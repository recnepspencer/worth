use crate::domain_computation::{
    WorthQueryGraphProviderFailure, WorthQueryGraphReceiptAdmissionDenial,
};

/// Failure to seal a completed provider step into a graph receipt.
#[derive(Clone, Debug, Eq, PartialEq)]
pub enum WorthQueryGraphCompletionDenial {
    RetainedCapacityExceeded,
    MissingProviderReceipt,
    InvalidArtifactDisposition,
    MissingProjection,
    Stream(WorthQueryGraphProviderFailure),
    Receipt(WorthQueryGraphReceiptAdmissionDenial),
}

worth_query_admission::query_denial_report!(WorthQueryGraphCompletionDenial, denial => {
    use worth_query_admission::query_denial_description as description;
    match denial {
        Self::RetainedCapacityExceeded => description!(
            "query.runtime.graph_completion.retained_capacity_exceeded",
            Exhausted,
            "Graph completion: retained capacity exceeded.",
        ),
        Self::MissingProviderReceipt => description!(
            "query.runtime.graph_completion.missing_provider_receipt",
            NotFound,
            "Graph completion: missing provider receipt.",
        ),
        Self::InvalidArtifactDisposition => description!(
            "query.runtime.graph_completion.invalid_artifact_disposition",
            Defect,
            "Graph completion: invalid artifact disposition.",
        ),
        Self::MissingProjection => description!(
            "query.runtime.graph_completion.missing_projection",
            NotFound,
            "Graph completion: missing projection.",
        ),
        Self::Stream(..) => description!("query.runtime.graph_completion.stream", InvalidInput, "Graph completion: stream."),
        Self::Receipt(..) => description!(
            "query.runtime.graph_completion.receipt",
            InvalidInput,
            "Graph completion: receipt.",
        ),
    }
});

impl std::error::Error for WorthQueryGraphCompletionDenial {
    fn source(&self) -> Option<&(dyn std::error::Error + 'static)> {
        match self {
            Self::Stream(cause) => Some(cause),
            Self::Receipt(cause) => Some(cause),
            Self::RetainedCapacityExceeded
            | Self::MissingProviderReceipt
            | Self::InvalidArtifactDisposition
            | Self::MissingProjection => None,
        }
    }
}
