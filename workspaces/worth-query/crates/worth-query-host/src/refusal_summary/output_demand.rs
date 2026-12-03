//! Output demand refusals project the report of the owning boundary.
use worth_query_execution::facade::primary_graph::{
    WorthQueryOutputDemandDenial, WorthQueryOutputDemandDenialKind, WorthQueryOutputReadCloseDenial,
};
use worth_query_publication::facade::application_entry::WorthQueryApplicationOutputDemandDenial;

use super::summary::{WorthQueryRefusalSummary as Summary, WorthQueryUserFacingRefusal};

impl WorthQueryUserFacingRefusal for WorthQueryOutputDemandDenial {
    fn user_summary(&self) -> Summary {
        Summary::from_denial(self)
    }
}

impl WorthQueryUserFacingRefusal for WorthQueryOutputDemandDenialKind {
    fn user_summary(&self) -> Summary {
        Summary::from_denial(self)
    }
}

impl WorthQueryUserFacingRefusal for WorthQueryApplicationOutputDemandDenial {
    fn user_summary(&self) -> Summary {
        match self {
            Self::Source(cause) => cause.user_summary().with_report(self),
            Self::Demand(cause) => cause.user_summary().with_report(self),
            _ => Summary::from_denial(self),
        }
    }
}

impl WorthQueryUserFacingRefusal for WorthQueryOutputReadCloseDenial {
    fn user_summary(&self) -> Summary {
        Summary::from_denial(self)
    }
}
