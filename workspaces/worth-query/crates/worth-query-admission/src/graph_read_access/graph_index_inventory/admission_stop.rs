use crate::admission_digest::AdmittedHashStop;
use crate::canonical_identity_derivation::WorthQueryCanonicalIdentityStop;
use crate::graph_read_access::AdmittedDigestTextStop;

#[derive(Debug)]
pub enum WorthQueryGraphIndexInventoryAdmissionStop<Stop> {
    Admission(Stop),
    Preparation {
        cause: Stop,
        context:
            crate::canonical_identity_derivation::WorthQueryCanonicalIdentityPreparationContext,
    },
    AccountingOverflow,
    AllocationUnavailable,
    AllocationFailed(std::collections::TryReserveError),
    UnsupportedPreparation,
    UnsupportedSortImplementation(worth_foundational::facade::CanonicalSortImplementationDenial),
}

impl<Stop> From<AdmittedHashStop<Stop>> for WorthQueryGraphIndexInventoryAdmissionStop<Stop> {
    fn from(stop: AdmittedHashStop<Stop>) -> Self {
        match stop {
            AdmittedHashStop::Admission(stop) => Self::Admission(stop),
            AdmittedHashStop::AccountingOverflow => Self::AccountingOverflow,
        }
    }
}

impl<Stop> From<AdmittedDigestTextStop<Stop>> for WorthQueryGraphIndexInventoryAdmissionStop<Stop> {
    fn from(stop: AdmittedDigestTextStop<Stop>) -> Self {
        match stop {
            AdmittedDigestTextStop::Admission(stop) => Self::Admission(stop),
            AdmittedDigestTextStop::AccountingOverflow => Self::AccountingOverflow,
        }
    }
}

impl<Stop> From<WorthQueryCanonicalIdentityStop<Stop>>
    for WorthQueryGraphIndexInventoryAdmissionStop<Stop>
{
    fn from(stop: WorthQueryCanonicalIdentityStop<Stop>) -> Self {
        match stop {
            WorthQueryCanonicalIdentityStop::Admission(stop) => Self::Admission(stop),
            WorthQueryCanonicalIdentityStop::Preparation { cause, context } => {
                Self::Preparation { cause, context }
            }
            WorthQueryCanonicalIdentityStop::AccountingOverflow => Self::AccountingOverflow,
            WorthQueryCanonicalIdentityStop::AllocationFailed(cause) => {
                Self::AllocationFailed(cause)
            }
            WorthQueryCanonicalIdentityStop::AllocationUnavailable => Self::AllocationUnavailable,
            WorthQueryCanonicalIdentityStop::Derivation(_)
            | WorthQueryCanonicalIdentityStop::Construction(_) => Self::UnsupportedPreparation,
            WorthQueryCanonicalIdentityStop::UnsupportedSortImplementation(cause) => {
                Self::UnsupportedSortImplementation(cause)
            }
        }
    }
}

crate::query_denial_report!(impl [Stop: std::error::Error + Send + Sync + 'static] WorthQueryGraphIndexInventoryAdmissionStop<Stop>, denial => {
    use crate::query_denial_description as description;
    match denial {
        Self::Admission(..) => description!(
            "query.admission.graph_index_inventory_admission.admission",
            InvalidInput,
            "Graph index inventory admission: admission.",
        ),
        Self::Preparation { .. } => description!(
            "query.admission.graph_index_inventory_admission.preparation",
            InvalidInput,
            "Graph index inventory admission: preparation.",
        ),
        Self::AccountingOverflow => description!(
            "query.admission.graph_index_inventory_admission.accounting_overflow",
            Exhausted,
            "Graph index inventory admission: accounting overflow.",
        ),
        Self::AllocationFailed(_) => description!(
            "query.admission.graph_index_inventory_admission.allocation_failed",
            Exhausted,
            "Query could not allocate canonical preparation storage.",
        ),
        Self::AllocationUnavailable => description!(
            "query.admission.graph_index_inventory_admission.allocation_unavailable",
            Exhausted,
            "Graph index inventory admission: allocation unavailable.",
        ),
        Self::UnsupportedPreparation => description!(
            "query.admission.graph_index_inventory_admission.unsupported_preparation",
            InvalidInput,
            "Graph index inventory admission: unsupported preparation.",
        ),
        Self::UnsupportedSortImplementation(..) => description!(
            "query.admission.graph_index_inventory_admission.unsupported_sort_implementation",
            InvalidInput,
            "Graph index inventory admission: unsupported sort implementation.",
        ),
    }
});

impl<Stop: std::error::Error + Send + Sync + 'static> std::error::Error
    for WorthQueryGraphIndexInventoryAdmissionStop<Stop>
{
    fn source(&self) -> Option<&(dyn std::error::Error + 'static)> {
        match self {
            Self::Admission(cause) => Some(cause),
            Self::AllocationFailed(cause) => Some(cause),
            Self::Preparation { cause, .. } => Some(cause),
            Self::AccountingOverflow
            | Self::AllocationUnavailable
            | Self::UnsupportedPreparation
            | Self::UnsupportedSortImplementation(..) => None,
        }
    }
}
