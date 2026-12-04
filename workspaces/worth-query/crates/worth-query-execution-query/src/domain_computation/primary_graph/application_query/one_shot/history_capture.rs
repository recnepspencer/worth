//! Captured history subjects leave only through the ordinary successful read completion.
use worth_query_declaration::facade::{
    application_query::ApplicationHistoryQueryBinding, application_schema::ApplicationSchema,
};

use super::WorthQueryApplicationOneShotResult;

use crate::domain_computation::primary_graph::application_query::history::SubjectQuery;
use crate::domain_computation::primary_graph::application_query::history::SubjectResult;

use crate::domain_computation::primary_graph::application_query::history::WorthQueryCapturedApplicationHistorySubjects;

/// The ordinary disclosed result and the exact generations captured from that result.
pub struct WorthQueryApplicationHistoryCaptureResult<
    Schema: ApplicationSchema,
    History: ApplicationHistoryQueryBinding<Schema>,
> {
    read: WorthQueryApplicationOneShotResult<
        SubjectQuery<Schema, History>,
        SubjectResult<Schema, History>,
    >,
    subjects: WorthQueryCapturedApplicationHistorySubjects<Schema, History>,
}

impl<Schema: ApplicationSchema, History: ApplicationHistoryQueryBinding<Schema>>
    WorthQueryApplicationHistoryCaptureResult<Schema, History>
{
    pub fn into_parts(
        self,
    ) -> (
        WorthQueryApplicationOneShotResult<
            SubjectQuery<Schema, History>,
            SubjectResult<Schema, History>,
        >,
        WorthQueryCapturedApplicationHistorySubjects<Schema, History>,
    ) {
        (self.read, self.subjects)
    }
}

mod coordination;
