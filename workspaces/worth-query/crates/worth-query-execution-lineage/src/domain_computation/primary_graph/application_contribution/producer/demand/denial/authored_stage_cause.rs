//! Preserve the cause reported by the owner of a refused authored stage.
use std::sync::Arc;
use worth_execution::report::Reportable;

use super::WorthQueryOutputDemandDenial;

#[derive(Clone, Debug)]
pub(super) struct AuthoredStageCause(Arc<dyn Reportable + Send + Sync>);

impl PartialEq for AuthoredStageCause {
    fn eq(&self, other: &Self) -> bool {
        Arc::ptr_eq(&self.0, &other.0)
    }
}
impl Eq for AuthoredStageCause {}

impl WorthQueryOutputDemandDenial {
    pub fn with_authored_stage_cause(mut self, cause: impl Reportable + Send + Sync) -> Self {
        self.evidence_mut().authored_stage = Some(AuthoredStageCause(Arc::new(cause)));
        self
    }

    pub(in super::super) fn authored_stage_cause(&self) -> Option<&dyn Reportable> {
        self.evidence
            .as_ref()?
            .authored_stage
            .as_ref()
            .map(|cause| cause.0.as_ref() as &dyn Reportable)
    }
}
