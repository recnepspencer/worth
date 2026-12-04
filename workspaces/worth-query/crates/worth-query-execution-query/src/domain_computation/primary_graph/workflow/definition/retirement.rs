//! Definition retirement preparation for one selected branch occurrence.

use crate::domain_computation::primary_graph::WorthQueryAdvancementDenialCommitExt as _;
use worth_query_declaration::facade::{
    application_capability::ApplicationCapabilityMarkerIdentity,
    application_program::ApplicationWorkflowSpec,
    application_schema::ApplicationOperationMarkerIdentity,
};
use worth_query_execution_attempt::facade::ports::workflow_read_set;
use worth_query_execution_attempt::facade::ports::AdmittedOperationExecutionPort as _;
use worth_query_execution_attempt::facade::ports::ProjectedReadSetInternalPort as _;
use worth_query_execution_runtime::facade::request_execution::phase_custody::execution_request_for;

use worth_query_execution_runtime::facade::ports::ProductBranchLeaseInternalPort as _;
use worth_query_execution_runtime::facade::request_execution::WorthQueryAdvancementPhase;
use worth_query_installation::facade::{
    ApplicationSchema, WorthQueryInstalledApplicationWorkflowSpec,
};

use super::{WorkflowDefinitionBindingDenial, WorkflowDefinitionPreparationDenial};
use crate::basis::WorthQueryProductBranchReadIdentity;
use crate::domain_computation::primary_graph::{
    PreparedWorkflowDefinitionRetirement, PublishedWorkflowDefinitionRef,
    WorkflowDefinitionRetirementOutcome, WorthQueryAdmittedApplicationOperation,
    WorthQueryApplicationIdempotencyBinding, WorthQuerySelectedProductOperation,
};

impl<Schema> WorthQuerySelectedProductOperation<'_, Schema>
where
    Schema: ApplicationSchema,
{
    fn prepare_workflow_definition_retirement<Capability, Operation, Input, Scope, Spec>(
        &self,
        execution: &worth_execution::ExecutionRequest<'_, '_>,
        installed: &WorthQueryInstalledApplicationWorkflowSpec<Schema, Spec>,
        definition: PublishedWorkflowDefinitionRef,
        admission: WorthQueryAdmittedApplicationOperation<Schema, Operation, Input, Scope>,
    ) -> Result<
        PreparedWorkflowDefinitionRetirement<Schema, Operation, Input, Scope>,
        WorkflowDefinitionPreparationDenial,
    >
    where
        Capability: ApplicationCapabilityMarkerIdentity<Schema = Schema> + 'static,
        Operation: ApplicationOperationMarkerIdentity<Schema> + 'static,
        Spec: ApplicationWorkflowSpec<Schema = Schema>,
    {
        let application = self.application();
        admission
            .validate_installed_entry(
                application.runtime.authority_identity(),
                &application.installed_schema.binding_identity(),
                &application.runtime.installed_operations,
            )
            .and_then(|()| admission.validate_current_authority())
            .map_err(|denial| WorkflowDefinitionPreparationDenial::Projection(denial.into()))?;

        if installed.schema_binding() != &self.application().installed_schema().binding_identity() {
            return Err(WorkflowDefinitionPreparationDenial::Binding(
                WorkflowDefinitionBindingDenial::ForeignSchema,
            ));
        }
        let selected = self.inspect_selected_program().map_err(|_| {
            WorkflowDefinitionPreparationDenial::Binding(
                WorkflowDefinitionBindingDenial::SelectedProgramUnavailable,
            )
        })?;
        if selected.revision() != installed.program_revision() {
            return Err(WorkflowDefinitionPreparationDenial::Binding(
                WorkflowDefinitionBindingDenial::ProgramRevisionChanged,
            ));
        }
        let selected_occurrence =
            WorthQueryProductBranchReadIdentity::from_observation(self.product().observation());
        let (_, projection, _) = self
            .application()
            .mutation_projection
            .project_admitted_operation_with_request(
                execution,
                &admission,
                |_, _| {},
                worth_execution::ExecutionAllocationPolicy::SystemAllocation,
            )
            .map_err(WorkflowDefinitionPreparationDenial::Projection)?
            .into_parts();
        let read_set = self
            .application()
            .begin_projected_application_read_attempt_with_request(
                execution,
                admission,
                projection,
                worth_execution::ExecutionAllocationPolicy::SystemAllocation,
            )
            .map_err(WorkflowDefinitionPreparationDenial::Attempt)?
            .complete_projected_dependencies_with_request(
                execution,
                crate::facade::runtime::ExecutionAllocationPolicy::SystemAllocation,
            )
            .map_err(WorkflowDefinitionPreparationDenial::Attempt)?;
        workflow_read_set::materialize_workflow_definition_retirement::<Capability, Spec, _, _, _, _>(
            read_set,
                execution,
                installed,
                definition,
                &selected_occurrence,
            )
            .map_err(WorkflowDefinitionPreparationDenial::Attempt)
    }
}

/// Narrow cross-crate adapter used by Publication's application-entry owner.
/// It is not a product-facing workflow API.
#[doc(hidden)]
pub struct WorthQueryWorkflowDefinitionRetirementAdapter;

impl WorthQueryWorkflowDefinitionRetirementAdapter {
    #[doc(hidden)]
    pub fn prepare<Schema, Capability, Operation, Input, Scope, Spec>(
        phase: &worth_query_execution_runtime::facade::request_execution::WorthQueryAdvancementPhase<'_>,
        selected: &dyn crate::ports::SelectedProductOperationRef<'_, Schema>,
        installed: &WorthQueryInstalledApplicationWorkflowSpec<Schema, Spec>,
        definition: PublishedWorkflowDefinitionRef,
        admission: WorthQueryAdmittedApplicationOperation<Schema, Operation, Input, Scope>,
    ) -> Result<
        PreparedWorkflowDefinitionRetirement<Schema, Operation, Input, Scope>,
        WorkflowDefinitionPreparationDenial,
    >
    where
        Schema: ApplicationSchema,
        Capability: ApplicationCapabilityMarkerIdentity<Schema = Schema> + 'static,
        Operation: ApplicationOperationMarkerIdentity<Schema> + 'static,
        Spec: ApplicationWorkflowSpec<Schema = Schema>,
    {
        let selected = selected.selected_inner();

        let phase_request = match execution_request_for(phase, &selected.application().runtime.product_runtime) {
            Ok(request) => request,
            Err(_) => return Err(WorkflowDefinitionPreparationDenial::Attempt(worth_query_execution_runtime::facade::WorthQueryApplicationAttemptDenial::new(worth_query_execution_contracts::facade::WorthQueryApplicationAttemptDenialKind::ForeignPhase, "workflow-phase"))),
        };
        let execution = &phase_request;

        selected
            .prepare_workflow_definition_retirement::<Capability, Operation, Input, Scope, Spec>(
                execution, installed, definition, admission,
            )
    }

    #[doc(hidden)]
    pub fn compare_and_commit<Schema, Operation, Input, Scope>(
        phase: &WorthQueryAdvancementPhase<'_>,

        runtime: &dyn crate::ports::ApplicationRuntimeRef<Schema>,
        prepared: PreparedWorkflowDefinitionRetirement<Schema, Operation, Input, Scope>,
        idempotency: WorthQueryApplicationIdempotencyBinding,
    ) -> WorkflowDefinitionRetirementOutcome
    where
        Schema: ApplicationSchema,
        Operation: 'static,
        Input: Clone + Send + Sync + 'static,
    {
        let runtime = runtime.runtime_inner();

        let phase_request = match execution_request_for(phase, &runtime.runtime.product_runtime) {
            Ok(request) => request,
            Err(cause) => {
                return WorkflowDefinitionRetirementOutcome::Application(
                    worth_query_execution_contracts::facade::WorthQueryAdvancementDenial::from(
                        cause,
                    )
                    .into_commit_outcome()
                    .landed()
                    .expect_err("a foreign phase cannot commit"),
                )
            }
        };
        let execution = &phase_request;

        runtime.compare_and_commit_workflow_definition_retirement(
            execution,
            phase,
            prepared,
            idempotency,
        )
    }
}
