//! Forwards a session's reading onto `worth-query-execution-query`.

use crate::domain_computation::primary_graph::application_runtime::WorthQueryPrimaryGraphApplicationRuntime;
use crate::domain_computation::primary_graph::ordinary_read::{
    WorthQueryInstalledReadingAnswer, WorthQuerySessionReading, WorthQuerySignalReadingRequest,
};
use serde::Serialize;
use worth_query_admission::facade::authenticated_principal::{
    WorthQueryAuthenticatedExternalPrincipal, WorthQueryRequestScope,
};
use worth_query_declaration::facade::application_schema::fragment::RecordSelection;
use worth_query_declaration::facade::application_schema::ApplicationSchema;
use worth_query_execution_query::facade::primary_graph::product_operation::WorthQuerySessionReadingDenial;
use worth_query_execution_runtime::facade::request_execution::WorthQueryAdvancementPhase;

impl<Schema: ApplicationSchema> WorthQueryPrimaryGraphApplicationRuntime<Schema> {
    /// Reading `R` for `caller`; see the execution-query owner.
    pub fn read_installed_reading<R>(
        &self,
        phase: &WorthQueryAdvancementPhase<'_>,
        branch: crate::basis::WorthQueryProductBranch,
        observation: Option<
            &crate::domain_computation::primary_graph::WorthQueryApplicationReadObservation,
        >,
        caller: &WorthQueryAuthenticatedExternalPrincipal<Schema>,
        request: &WorthQueryRequestScope,
        root: &<R::Root as RecordSelection>::Value,
        parameters: &R::Parameters,
        overlay: Option<WorthQuerySignalReadingRequest<'_>>,
    ) -> Result<
        WorthQueryInstalledReadingAnswer<R::Value>,
        WorthQuerySessionReadingDenial<R::Stopped>,
    >
    where
        R: WorthQuerySessionReading<Schema>,
        R::Parameters: Serialize,
        R::Value: Send + Sync + 'static,
        <R::Root as RecordSelection>::Value: Clone,
    {
        self.inner.read_installed_reading::<R>(
            phase,
            branch,
            observation,
            caller,
            request,
            root,
            parameters,
            overlay,
        )
    }
}
