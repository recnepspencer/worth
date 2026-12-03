//! Refusals opening Home diagnostics and commit observers.
use crate::application_home::diagnostics::DiagnosticsDenial;
use crate::background::commit_watch::WorthQueryCommitWatchDenial;

use super::summary::{WorthQueryRefusalSummary as Summary, WorthQueryUserFacingRefusal};

impl WorthQueryUserFacingRefusal for DiagnosticsDenial {
    fn user_summary(&self) -> Summary {
        Summary::from_denial(self)
    }
}

impl WorthQueryUserFacingRefusal for WorthQueryCommitWatchDenial {
    fn user_summary(&self) -> Summary {
        Summary::from_denial(self)
    }
}
