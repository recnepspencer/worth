//! Disclosure-safe summaries for live observation refusals.
use worth_query_execution::facade::observed::{ObservedDenial, ObservedReadingDenial};

use super::summary::{WorthQueryRefusalSummary as Summary, WorthQueryUserFacingRefusal};

impl WorthQueryUserFacingRefusal for ObservedDenial {
    fn user_summary(&self) -> Summary {
        Summary::from_denial(self)
    }
}

impl WorthQueryUserFacingRefusal for ObservedReadingDenial {
    fn user_summary(&self) -> Summary {
        Summary::from_denial(self)
    }
}
