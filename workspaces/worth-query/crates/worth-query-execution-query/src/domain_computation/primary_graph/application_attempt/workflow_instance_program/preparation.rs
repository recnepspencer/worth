use crate::domain_computation::primary_graph::application_attempt::workflow_deadline::WorkflowPreparationTime;
use worth_query_execution_attempt::facade::ports::workflow_read_set;
use worth_query_execution_attempt::facade::ports::AdmittedOperationExecutionPort as _;
use worth_query_execution_attempt::facade::ports::AdmittedOperationExecutionPort as _;
use worth_query_execution_attempt::facade::ports::ProjectedReadSetInternalPort as _;
use worth_query_execution_attempt::facade::ports::{
    CompleteReadSetInternalPort as _, EffectProgramInternalPort as _,
};
use worth_query_execution_runtime::facade::ports::ProductBranchLeaseInternalPort as _;
mod adapter;
use worth_query_declaration::facade::{
    application_capability::ApplicationCapabilityMarkerIdentity,
    application_program::ApplicationWorkflowSpec,
    application_schema::ApplicationOperationMarkerIdentity,
};
use worth_query_execution_runtime::facade::request_execution::WorthQueryAdvancementPhase;
use worth_query_installation::facade::{
    ApplicationSchema, WorthQueryInstalledApplicationWorkflowSpec,
};

use super::{
    PreparedWorkflowInstanceCancellation, PreparedWorkflowInstanceStart,
    PublishedWorkflowDefinitionRef, PublishedWorkflowInstanceRef,
    WorkflowInstanceCancellationOutcome, WorkflowInstanceStartOutcome,
};
use crate::domain_computation::primary_graph::application_attempt::{
    WorthQueryCompleteApplicationReadSet, WorthQueryProjectedApplicationMutation,
};
use crate::domain_computation::primary_graph::workflow::instance::WorkflowSuccession;
use crate::domain_computation::primary_graph::{
    WorthQueryAdmittedApplicationOperation, WorthQueryApplicationAttemptDenial,
    WorthQueryApplicationIdempotencyBinding, WorthQueryOperationProjectionDenial,
    WorthQuerySelectedProductOperation,
};

/// Why a workflow instance request could not bind to the branch's program: the installed
/// spec belongs to another schema, the adopted program could not be inspected, the branch
/// runs another program revision, or the branch advanced between selection and read-set
/// assembly.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum WorkflowInstanceBindingDenial {
    ForeignSchema,
    SelectedProgramUnavailable,
    ProgramRevisionChanged,
    SelectedOccurrenceChanged,
}

/// Why a workflow instance start, migration, fork continuation or cancellation did not
/// prepare.
#[derive(Debug)]
pub enum WorkflowInstancePreparationDenial {
    Binding(WorkflowInstanceBindingDenial),
    Projection(WorthQueryOperationProjectionDenial),
    Attempt(WorthQueryApplicationAttemptDenial),
}

impl std::fmt::Display for WorkflowInstanceBindingDenial {
    fn fmt(&self, formatter: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        formatter.write_str(match self {
            Self::ForeignSchema => "The workflow instance belongs to another schema.",
            Self::SelectedProgramUnavailable => "The selected workflow program is unavailable.",
            Self::ProgramRevisionChanged => "The workflow program revision changed.",
            Self::SelectedOccurrenceChanged => "The selected workflow occurrence changed.",
        })
    }
}

impl std::error::Error for WorkflowInstanceBindingDenial {
    fn source(&self) -> Option<&(dyn std::error::Error + 'static)> {
        None
    }
}

impl std::fmt::Display for WorkflowInstancePreparationDenial {
    fn fmt(&self, formatter: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::Binding(denial) => denial.fmt(formatter),
            Self::Projection(denial) => denial.fmt(formatter),
            Self::Attempt(denial) => denial.fmt(formatter),
        }
    }
}

impl std::error::Error for WorkflowInstancePreparationDenial {
    fn source(&self) -> Option<&(dyn std::error::Error + 'static)> {
        match self {
            Self::Binding(cause) => Some(cause),
            Self::Projection(cause) => Some(cause),
            Self::Attempt(cause) => Some(cause),
        }
    }
}

impl<Schema> WorthQuerySelectedProductOperation<'_, Schema>
where
    Schema: ApplicationSchema,
{
    pub fn prepare_workflow_instance_start<Capability, Operation, Input, Scope, Spec>(
        &self,
        execution: &worth_execution::ExecutionRequest<'_, '_>,
        installed: &WorthQueryInstalledApplicationWorkflowSpec<Schema, Spec>,
        published: PublishedWorkflowDefinitionRef,
        start_key_identity: [u8; 32],
        admission: WorthQueryAdmittedApplicationOperation<Schema, Operation, Input, Scope>,
    ) -> Result<
        PreparedWorkflowInstanceStart<Schema, Operation, Input, Scope>,
        WorkflowInstancePreparationDenial,
    >
    where
        Capability: ApplicationCapabilityMarkerIdentity<Schema = Schema> + 'static,
        Operation: ApplicationOperationMarkerIdentity<Schema> + 'static,
        Spec: ApplicationWorkflowSpec<Schema = Schema>,
    {
        let admitted_time = WorkflowPreparationTime::from_admitted_at(admission.admitted_at());
        workflow_read_set::materialize_workflow_instance_start::<Capability, Spec, _, _, _, _>(
            self.begin_instance_read_set(execution, installed, admission)?,
            execution,
            installed,
            published,
            start_key_identity,
            &admitted_time,
        )
        .map_err(WorkflowInstancePreparationDenial::Attempt)
    }

    #[allow(clippy::too_many_arguments)]
    pub fn prepare_workflow_instance_migration<Capability, Operation, Input, Scope, Spec>(
        &self,
        execution: &worth_execution::ExecutionRequest<'_, '_>,
        installed: &WorthQueryInstalledApplicationWorkflowSpec<Schema, Spec>,
        succession: WorkflowSuccession,
        source: PublishedWorkflowInstanceRef,
        target: PublishedWorkflowDefinitionRef,
        resume_at: &str,
        start_key_identity: [u8; 32],
        admission: WorthQueryAdmittedApplicationOperation<Schema, Operation, Input, Scope>,
    ) -> Result<
        PreparedWorkflowInstanceStart<Schema, Operation, Input, Scope>,
        WorkflowInstancePreparationDenial,
    >
    where
        Capability: ApplicationCapabilityMarkerIdentity<Schema = Schema> + 'static,
        Operation: ApplicationOperationMarkerIdentity<Schema> + 'static,
        Spec: ApplicationWorkflowSpec<Schema = Schema>,
    {
        let admitted_time = WorkflowPreparationTime::from_admitted_at(admission.admitted_at());
        workflow_read_set::materialize_workflow_instance_migration::<Capability, Spec, _, _, _, _>(
            self.begin_instance_read_set(execution, installed, admission)?,
            execution,
            installed,
            succession,
            source,
            target,
            resume_at,
            start_key_identity,
            &admitted_time,
        )
        .map_err(WorkflowInstancePreparationDenial::Attempt)
    }

    pub fn prepare_workflow_instance_cancellation<Capability, Operation, Input, Scope, Spec>(
        &self,
        execution: &worth_execution::ExecutionRequest<'_, '_>,
        installed: &WorthQueryInstalledApplicationWorkflowSpec<Schema, Spec>,
        instance: PublishedWorkflowInstanceRef,
        cancel_key_identity: [u8; 32],
        admission: WorthQueryAdmittedApplicationOperation<Schema, Operation, Input, Scope>,
    ) -> Result<
        PreparedWorkflowInstanceCancellation<Schema, Operation, Input, Scope>,
        WorkflowInstancePreparationDenial,
    >
    where
        Capability: ApplicationCapabilityMarkerIdentity<Schema = Schema> + 'static,
        Operation: ApplicationOperationMarkerIdentity<Schema> + 'static,
        Spec: ApplicationWorkflowSpec<Schema = Schema>,
    {
        workflow_read_set::materialize_workflow_instance_cancellation::<Capability, Spec, _, _, _, _>(
            self.begin_instance_read_set(execution, installed, admission)?,
                execution,
                installed,
                instance,
                cancel_key_identity,
            )
            .map_err(WorkflowInstancePreparationDenial::Attempt)
    }

    pub fn begin_instance_read_set<Operation, Input, Scope, Spec>(
        &self,
        execution: &worth_execution::ExecutionRequest<'_, '_>,
        installed: &WorthQueryInstalledApplicationWorkflowSpec<Schema, Spec>,
        admission: WorthQueryAdmittedApplicationOperation<Schema, Operation, Input, Scope>,
    ) -> Result<
        WorthQueryCompleteApplicationReadSet<
            Schema,
            Operation,
            Input,
            Scope,
            WorthQueryProjectedApplicationMutation,
        >,
        WorkflowInstancePreparationDenial,
    >
    where
        Operation: ApplicationOperationMarkerIdentity<Schema> + 'static,
        Spec: ApplicationWorkflowSpec<Schema = Schema>,
    {
        if installed.schema_binding() != &self.application().installed_schema().binding_identity() {
            return Err(WorkflowInstancePreparationDenial::Binding(
                WorkflowInstanceBindingDenial::ForeignSchema,
            ));
        }
        let selected = self.inspect_selected_program().map_err(|_| {
            WorkflowInstancePreparationDenial::Binding(
                WorkflowInstanceBindingDenial::SelectedProgramUnavailable,
            )
        })?;
        if selected.revision() != installed.program_revision() {
            return Err(WorkflowInstancePreparationDenial::Binding(
                WorkflowInstanceBindingDenial::ProgramRevisionChanged,
            ));
        }
        let selected_occurrence =
            crate::basis::WorthQueryProductBranchReadIdentity::from_observation(
                self.product().observation(),
            );
        let (_, projection, _) = self
            .application()
            .mutation_projection
            .project_admitted_operation_with_request(
                execution,
                &admission,
                |_, _| {},
                worth_execution::ExecutionAllocationPolicy::SystemAllocation,
            )
            .map_err(WorkflowInstancePreparationDenial::Projection)?
            .into_parts();
        let read_set = self
            .application()
            .begin_projected_application_read_attempt_with_request(
                execution,
                admission,
                projection,
                worth_execution::ExecutionAllocationPolicy::SystemAllocation,
            )
            .map_err(WorkflowInstancePreparationDenial::Attempt)?
            .complete_projected_dependencies_with_request(
                execution,
                crate::facade::runtime::ExecutionAllocationPolicy::SystemAllocation,
            )
            .map_err(WorkflowInstancePreparationDenial::Attempt)?;
        if selected_occurrence
            != crate::basis::WorthQueryProductBranchReadIdentity::from_observation(
                read_set.lease().product().observation(),
            )
        {
            return Err(WorkflowInstancePreparationDenial::Binding(
                WorkflowInstanceBindingDenial::SelectedOccurrenceChanged,
            ));
        }
        Ok(read_set)
    }
}

/// Prepares and commits every instance lifecycle request: start, migration,
/// fork continuation and cancellation. Each is admitted through the
/// application's instance binding, the same intent a start uses, so one
/// capability governs an instance from its start to its end.
#[doc(hidden)]
pub struct WorthQueryWorkflowInstanceAdapter;
