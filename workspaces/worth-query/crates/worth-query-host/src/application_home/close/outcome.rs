//! A released Home and its inert Query custody.
use super::{ApplicationHomeCloseOutcome, WorthQueryRetiredHomeQuery};

pub struct WorthQueryApplicationHomeClosed {
    pub(super) outcome: ApplicationHomeCloseOutcome,
    pub(super) retired_query: Option<WorthQueryRetiredHomeQuery>,
}
impl WorthQueryApplicationHomeClosed {
    pub fn is_closed(&self) -> bool {
        matches!(self.outcome, ApplicationHomeCloseOutcome::Closed { .. })
    }
    pub(in crate::application_home) fn into_parts(
        self,
    ) -> (
        ApplicationHomeCloseOutcome,
        Option<WorthQueryRetiredHomeQuery>,
    ) {
        (self.outcome, self.retired_query)
    }
    pub fn outcome(&self) -> &ApplicationHomeCloseOutcome {
        &self.outcome
    }
    /// Arbitrary inert supplier destruction runs only outside budgeted close.
    pub fn reclaim(self) {
        let (outcome, retired_query) = self.into_parts();
        drop(outcome);
        if let Some(retired_query) = retired_query {
            retired_query.reclaim();
        }
    }
}
