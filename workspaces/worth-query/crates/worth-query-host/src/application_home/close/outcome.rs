//! A released Home and its inert Query custody.
use super::{ApplicationHomeCloseOutcome, WorthQueryRetiredHomeQuery};

pub enum WorthQueryApplicationHomeCloseReport {
    Directory(ApplicationHomeCloseOutcome),
    Memory(worth_runtime_world::facade::RuntimeWorldCloseReport),
}

pub struct WorthQueryApplicationHomeClosed {
    pub(super) outcome: WorthQueryApplicationHomeCloseReport,
    pub(super) retired_query: Option<WorthQueryRetiredHomeQuery>,
}
impl WorthQueryApplicationHomeClosed {
    pub fn is_closed(&self) -> bool {
        true
    }
    pub(in crate::application_home) fn into_parts(
        self,
    ) -> (
        WorthQueryApplicationHomeCloseReport,
        Option<WorthQueryRetiredHomeQuery>,
    ) {
        (self.outcome, self.retired_query)
    }
    pub fn outcome(&self) -> &WorthQueryApplicationHomeCloseReport {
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
