//! Admit the typed operation input capture under this application's phase.
use super::WorthQueryPrimaryGraphApplicationRuntime;
use worth_query_admission::facade::authenticated_principal::WorthQueryRequestScope;
use worth_query_declaration::facade::{
    application_operation::ApplicationEncodedInput,
    application_schema::ApplicationStructuredValueBinding,
};
use worth_query_execution_query::facade::domain_computation::primary_graph::application_runtime::operation_input_capture::freeze_operation_input;
use worth_query_execution_runtime::facade::{
    request_execution::WorthQueryAdvancementPhase, WorthQueryOperationInputCaptureDenial,
};
use worth_query_installation::facade::ApplicationSchema;

impl<Schema: ApplicationSchema> WorthQueryPrimaryGraphApplicationRuntime<Schema> {
    pub fn capture_operation_input_in_advancement<InputBinding>(
        &self,
        phase: &WorthQueryAdvancementPhase<'_>,
        _: &crate::publication_boundary::WorthQueryProgramPublicationAccess,
        request: &WorthQueryRequestScope,
        original: &InputBinding::Value,
    ) -> Result<ApplicationEncodedInput<InputBinding>, WorthQueryOperationInputCaptureDenial>
    where
        InputBinding: ApplicationStructuredValueBinding,
        InputBinding::Value: Clone + serde::Serialize + Send + Sync,
    {
        let execution = phase
            .checked_execution_request_for(&self.inner.product_runtime)
            .map_err(WorthQueryOperationInputCaptureDenial::Execution)?;
        freeze_operation_input::<InputBinding>(&execution, request, original)
    }
}
