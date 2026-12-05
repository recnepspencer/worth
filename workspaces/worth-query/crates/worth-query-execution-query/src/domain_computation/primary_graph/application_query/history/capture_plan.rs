//! An admitted SubjectRead and its independent history governance share one genuine session.
use worth_query_declaration::facade::application_query::ApplicationHistoryQueryBinding;
use worth_query_declaration::facade::application_schema::ApplicationSchema;
use worth_query_installation::facade::WorthQueryInstalledApplicationHistoryQuery;

use super::HistoryMetadataAdmission;
use super::SubjectPlan;

use worth_query_execution_contracts::facade::WorthQueryApplicationHistoryCaptureLimits;

/// A capture can only consume the SubjectRead plan whose session admitted both decisions.
pub struct WorthQueryAdmittedApplicationHistoryCapture<
    'a,
    Schema: ApplicationSchema,
    History: ApplicationHistoryQueryBinding<Schema>,
> {
    pub(crate) history: &'a WorthQueryInstalledApplicationHistoryQuery<Schema, History>,
    pub(crate) plan: SubjectPlan<'a, Schema, History>,
    pub(crate) metadata: HistoryMetadataAdmission,
    pub(crate) limits: WorthQueryApplicationHistoryCaptureLimits,
}

mod coordination;
