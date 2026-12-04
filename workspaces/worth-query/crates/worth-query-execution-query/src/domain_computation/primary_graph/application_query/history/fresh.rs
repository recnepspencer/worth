//! Original source readmission retains actual issued guards through the whole page action.
use worth_query_admission::facade::authenticated_principal::{
    WorthQueryAuthenticatedExternalPrincipal, WorthQueryRequestScope,
};
use worth_query_declaration::facade::{
    application_query::ApplicationHistoryQueryBinding, application_schema::ApplicationSchema,
};
use worth_query_execution_lineage::facade::ports::ObservedSourceInternalPort as _;
use worth_query_execution_lineage::facade::primary_graph::request_context::WorthQueryProductQueryControls;
use worth_query_execution_runtime::facade::request_execution::phase_custody::execution_request_for;

use worth_query_installation::facade::WorthQueryInstalledApplicationHistoryQuery;

use super::super::{
    admission::FreshQueryPermissionStop,
    disclosure::WorthQueryPendingApplicationQueryGovernance as Pending,
};
use super::{
    HistoryMetadataAdmission, SubjectAccess, SubjectPlan,
    WorthQueryApplicationHistoryDenial as Denial,
    WorthQueryCapturedApplicationHistorySubjects as Subjects,
};
use crate::domain_computation::primary_graph::{
    WorthQueryPrimaryGraphApplicationRuntime, WorthQuerySelectedProductOperation,
};

mod opening;
mod paging;

type PendingDecisions = (Option<Pending>, Option<Pending>);

#[allow(clippy::too_many_arguments)]
fn with_session<'application, Schema, History, Output>(
    application: &'application WorthQueryPrimaryGraphApplicationRuntime<Schema>,
    execution: worth_execution::ExecutionRequest<'_, '_>,
    history: &'application WorthQueryInstalledApplicationHistoryQuery<Schema, History>,
    external: &WorthQueryAuthenticatedExternalPrincipal<Schema>,
    subjects: &Subjects<Schema, History>,
    security: WorthQuerySelectedProductOperation<'application, Schema>,
    truth: &WorthQuerySelectedProductOperation<'application, Schema>,
    request: &'application WorthQueryRequestScope,
    authorize: impl for<'fresh> FnOnce(
        &SubjectAccess<'fresh, Schema, History>,
    ) -> Result<PendingDecisions, Denial>,
    operation: impl for<'fresh> FnOnce(
        SubjectPlan<'fresh, Schema, History>,
        HistoryMetadataAdmission,
    ) -> Result<Output, Denial>,
) -> Result<Output, Denial>
where
    Schema: ApplicationSchema,
    History: ApplicationHistoryQueryBinding<Schema>,
{
    if !std::ptr::eq(application, truth.application()) {
        return Err(Denial::SubjectMismatch);
    }
    let shared_truth = truth
        .retain_selection(&execution)
        .map_err(Denial::Selection)?;
    let (_, controls) = security
        .retained_query_controls(
            &execution,
            shared_truth,
            History::IDENTITY,
            WorthQueryProductQueryControls::new(std::num::NonZeroUsize::MIN, request),
        )
        .map_err(Denial::Query)?;
    application
        .with_fresh_retained_query_access(
            &execution,
            history.subject_read(),
            None,
            external,
            subjects.owner.observed.source(),
            truth,
            controls,
            |access, source, _principal, _scope| {
                // A later occupant with the same descriptive scope key cannot lend
                // disclosure to the captured generation, even when ordinary readmission permits that key.
                if access.scope().entity_id() != subjects.owner.observed.source().model_root() {
                    return Err(FreshQueryPermissionStop::Inspect(Denial::SubjectMismatch));
                }
                let (subject_pending, history_pending) =
                    authorize(&access).map_err(FreshQueryPermissionStop::Inspect)?;
                let (parameters, controls) = source.into_parts();
                let mut plan = application
                    .finish_application_query_readmission(
                        &execution,
                        history.subject_read().query(),
                        &access,
                        parameters,
                        controls,
                        subject_pending,
                    )
                    .map_err(FreshQueryPermissionStop::Query)?;
                let metadata = application
                    .admit_application_history_metadata(
                        &execution,
                        history,
                        &mut plan,
                        history_pending,
                    )
                    .map_err(FreshQueryPermissionStop::Inspect)?;
                operation(plan, metadata).map_err(FreshQueryPermissionStop::Inspect)
            },
        )
        .map_err(|cause| cause.into_denial(Denial::Principal, Denial::Scope, Denial::Query))
}

fn request_for<'scope, Schema: ApplicationSchema>(
    application: &WorthQueryPrimaryGraphApplicationRuntime<Schema>,
    phase: &worth_query_execution_runtime::facade::request_execution::WorthQueryAdvancementPhase<
        'scope,
    >,
) -> Result<worth_execution::ExecutionRequest<'scope, 'scope>, Denial> {
    execution_request_for(phase, &application.runtime.product_runtime).map_err(|_| {
        Denial::Authorization(worth_query_execution_runtime::facade::WorthQueryOperationAuthorizationDenial::new(
            worth_query_execution_contracts::facade::WorthQueryOperationAuthorizationDenialKind::Refused(
                worth_query_execution_contracts::facade::WorthQueryOperationAuthorizationRefusalKind::ForeignPhase,
            ), "history-phase",
        ))
    })
}
