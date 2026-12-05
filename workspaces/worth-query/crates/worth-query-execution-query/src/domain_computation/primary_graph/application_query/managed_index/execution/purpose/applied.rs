//! Applied provider work uses the same installed capacity and session issuer.
use super::*;
use crate::domain_computation::provider_session::{
    ManagedIndexReadSource, WorthQueryAppliedSourceRead,
};
use worth_query_execution_layout::facade::schema_layout::WorthQueryPrimaryGraphLayout;

pub fn start<'a, 'request, 'authority, S: ApplicationSchema>(
    execution: &ExecutionRequest<'request, 'authority>,
    application: &'a WorthQueryPrimaryGraphApplicationRuntime<S>,
    parent: &'a WorthQueryManagedGraphWorkSession<WorthQueryPrimaryGraphLayout>,
    request: &'a WorthQueryRequestScope,
    association: &WorthQueryInstalledManagedIndexParent,
    source: Arc<WorthQueryAppliedSourceRead>,
    allocation: &Arc<SourceFactsAllocation>,
) -> Result<
    WorthQueryManagedIndexReadSession<'a, 'request, 'authority, WorthQueryPrimaryGraphLayout>,
    Denial,
> {
    super::start_with_source(
        execution,
        application,
        parent,
        request,
        association,
        ManagedIndexReadSource::Applied(source),
        allocation,
    )
}
