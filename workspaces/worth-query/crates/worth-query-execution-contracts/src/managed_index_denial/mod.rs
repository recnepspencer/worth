//! Managed-index controlled work stops and retained provider refusal vocabulary.

pub mod control;
pub mod provider_failure;
pub mod stop;

pub use control::WorthQueryManagedIndexControl;
pub use provider_failure::WorthQueryManagedIndexProviderFailure;
pub use stop::{WorthQueryManagedIndexProviderStop, WorthQueryManagedIndexStop};

/// A controlled request refusal or the provider's retained concrete domain cause.
#[derive(Clone, Debug, Eq, PartialEq)]
pub enum WorthQueryManagedIndexWorkDenial {
    Controlled(WorthQueryManagedIndexStop),
    Provider(WorthQueryManagedIndexProviderFailure),
}

impl worth_execution::ChargedBytes for WorthQueryManagedIndexWorkDenial {
    fn additional_charged_bytes(&self) -> u64 {
        match self {
            Self::Provider(cause) => cause.retained_payload_bytes(),
            Self::Controlled(_) => 0,
        }
    }
}

impl From<WorthQueryManagedIndexStop> for WorthQueryManagedIndexWorkDenial {
    fn from(cause: WorthQueryManagedIndexStop) -> Self {
        Self::Controlled(cause)
    }
}

use worth_relational::facade::indexes::InversePredicateTreeDenial;

impl From<InversePredicateTreeDenial> for WorthQueryManagedIndexWorkDenial {
    fn from(denial: InversePredicateTreeDenial) -> Self {
        match denial {
            InversePredicateTreeDenial::CapacityOverflow => {
                WorthQueryManagedIndexStop::CapacityOverflow
            }
            InversePredicateTreeDenial::DuplicateSlot => WorthQueryManagedIndexStop::ForeignNode,
            InversePredicateTreeDenial::Request(cause) => {
                WorthQueryManagedIndexStop::Request(cause)
            }
        }
        .into()
    }
}

worth_query_admission::query_denial_report!(WorthQueryManagedIndexWorkDenial, denial => {
    use worth_query_admission::query_denial_description as description;
    match denial {
        Self::Controlled(cause) => description!(
            "query.contracts.managed_index_work.controlled",
            from cause,
            "Managed index work: controlled.",
        ),
        Self::Provider(cause) => description!(
            "query.contracts.managed_index_work.provider",
            from cause,
            "Managed index work: provider.",
        ),
    }
});

impl std::error::Error for WorthQueryManagedIndexWorkDenial {
    fn source(&self) -> Option<&(dyn std::error::Error + 'static)> {
        match self {
            Self::Controlled(cause) => Some(cause),
            Self::Provider(cause) => Some(cause),
        }
    }
}
