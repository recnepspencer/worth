use super::*;

crate::query_denial_report!(impl [Stop: std::error::Error + Send + Sync + 'static] WorthQueryGraphWorkReviewAdmissionStop<Stop>, denial => {
    use crate::query_denial_description as description;
    match denial {
        Self::Admission(..) => description!(
            "query.admission.graph_work_review_admission.admission",
            InvalidInput,
            "Graph work review admission: admission.",
        ),
        Self::Denial(cause) => description!(
            "query.admission.graph_work_review_admission.denial",
            from cause,
            "Graph work review admission: denial.",
        ),
        Self::AccountingOverflow => description!(
            "query.admission.graph_work_review_admission.accounting_overflow",
            Exhausted,
            "Graph work review admission: accounting overflow.",
        ),
    }
});

impl<Stop: std::error::Error + Send + Sync + 'static> std::error::Error
    for WorthQueryGraphWorkReviewAdmissionStop<Stop>
{
    fn source(&self) -> Option<&(dyn std::error::Error + 'static)> {
        match self {
            Self::Admission(cause) => Some(cause),
            Self::Denial(cause) => Some(cause),
            Self::AccountingOverflow => None,
        }
    }
}

crate::query_denial_report!(impl [Stop: std::error::Error + Send + Sync + 'static] WorthQueryGraphWorkCapacityAdmissionStop<Stop>, denial => {
    use crate::query_denial_description as description;
    match denial {
        Self::Admission(..) => description!(
            "query.admission.graph_work_capacity_admission.admission",
            InvalidInput,
            "Graph work capacity admission: admission.",
        ),
        Self::Denial(cause) => description!(
            "query.admission.graph_work_capacity_admission.denial",
            from cause,
            "Graph work capacity admission: denial.",
        ),
        Self::AccountingOverflow => description!(
            "query.admission.graph_work_capacity_admission.accounting_overflow",
            Exhausted,
            "Graph work capacity admission: accounting overflow.",
        ),
    }
});

impl<Stop: std::error::Error + Send + Sync + 'static> std::error::Error
    for WorthQueryGraphWorkCapacityAdmissionStop<Stop>
{
    fn source(&self) -> Option<&(dyn std::error::Error + 'static)> {
        match self {
            Self::Admission(cause) => Some(cause),
            Self::Denial(cause) => Some(cause),
            Self::AccountingOverflow => None,
        }
    }
}
