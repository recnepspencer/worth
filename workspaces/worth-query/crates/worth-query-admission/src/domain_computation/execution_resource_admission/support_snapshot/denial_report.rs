use super::*;

crate::query_denial_report!(impl [Stop: std::error::Error + Send + Sync + 'static] WorthQueryGraphProviderLookupStop<Stop>, denial => {
    use crate::query_denial_description as description;
    match denial {
        Self::Admission(..) => description!(
            "query.admission.graph_provider_lookup.admission",
            InvalidInput,
            "Graph provider lookup: admission.",
        ),
        Self::AccountingOverflow => description!(
            "query.admission.graph_provider_lookup.accounting_overflow",
            Exhausted,
            "Graph provider lookup: accounting overflow.",
        ),
    }
});

impl<Stop: std::error::Error + Send + Sync + 'static> std::error::Error
    for WorthQueryGraphProviderLookupStop<Stop>
{
    fn source(&self) -> Option<&(dyn std::error::Error + 'static)> {
        match self {
            Self::Admission(cause) => Some(cause),
            Self::AccountingOverflow => None,
        }
    }
}
