use worth_query_execution_attempt::facade::ports::AdmittedOperationExecutionPort as _;
use crate::domain_computation::primary_graph::application_attempt::workflow_deadline::WorkflowPreparationTime;
use worth_query_declaration::facade::{
    application_capability::ApplicationCapabilityMarkerIdentity,
    application_program::ApplicationWorkflowSpec,
    application_schema::ApplicationOperationMarkerIdentity,
};
use worth_query_execution_attempt::facade::ports::workflow_read_set;
use worth_query_execution_attempt::facade::ports::AdmittedOperationExecutionPort as _;
use worth_query_installation::facade::{ApplicationSchema, WorthQueryInstalledApplicationWorkflowSpec};

use super::{
    PreparedWorkflowAdvance, RequiredWorkflowOperation, WorkflowProgressOutcome,
    WorkflowTransitionRequestKind,
};
use crate::domain_computation::primary_graph::{
    PublishedWorkflowInstanceRef, WorthQueryAdmittedApplicationOperation,
    WorthQueryApplicationAttemptDenial, WorthQueryApplicationIdempotencyBinding,
    WorthQueryOperationProjectionDenial, WorthQuerySelectedProductOperation,
};

#[path = "preparation/actor_denial.rs"]
mod actor_denial;
mod adapter_body;
#[path = "preparation/adapter_commit.rs"]
mod adapter_commit;
#[path = "preparation/adapter_owner.rs"]
mod adapter_owner;
#[path = "preparation/adapter_replay.rs"]
mod adapter_replay;
#[path = "preparation/local_actions.rs"]
mod local_actions;
pub use local_actions::validate_action_admission;
mod observation;
/// Which authored local action the binding requests; never a destination or authority.
pub use worth_query_execution_attempt::facade::domain_computation::primary_graph::application_attempt::workflow_transition_program::local_actions::WorkflowLocalActionKind;

/// Why a workflow transition could not bind to the branch's program: the installed spec
/// belongs to another schema, the adopted program could not be inspected, the branch runs
/// another program revision, or the branch advanced between selection and read-set
/// assembly.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum WorkflowTransitionBindingDenial {
    ForeignSchema,
    SelectedProgramUnavailable,
    ProgramRevisionChanged,
    SelectedOccurrenceChanged,
}

/// Why a workflow transition did not prepare.
#[derive(Debug)]
pub enum WorkflowTransitionPreparationDenial {
    Binding(WorkflowTransitionBindingDenial),
    Projection(WorthQueryOperationProjectionDenial),
    Attempt(WorthQueryApplicationAttemptDenial),
    IdempotencyInspection(
        crate::domain_computation::primary_graph::WorthQueryApplicationIdempotencyResolutionDenial,
    ),
}

impl std::fmt::Display for WorkflowTransitionBindingDenial {
    fn fmt(&self, formatter: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        formatter.write_str(match self {
            Self::ForeignSchema => "The workflow transition belongs to another schema.",
            Self::SelectedProgramUnavailable => "The selected workflow program is unavailable.",
            Self::ProgramRevisionChanged => "The workflow program revision changed.",
            Self::SelectedOccurrenceChanged => "The selected workflow occurrence changed.",
        })
    }
}

impl std::error::Error for WorkflowTransitionBindingDenial {
    fn source(&self) -> Option<&(dyn std::error::Error + 'static)> {
        None
    }
}

impl std::fmt::Display for WorkflowTransitionPreparationDenial {
    fn fmt(&self, formatter: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::Binding(denial) => denial.fmt(formatter),
            Self::Projection(denial) => denial.fmt(formatter),
            Self::Attempt(denial) => denial.fmt(formatter),
            Self::IdempotencyInspection(denial) => {
                write!(formatter, "workflow settlement custody: {denial:?}")
            }
        }
    }
}

impl std::error::Error for WorkflowTransitionPreparationDenial {
    fn source(&self) -> Option<&(dyn std::error::Error + 'static)> {
        match self {
            Self::Binding(cause) => Some(cause),
            Self::Projection(cause) => Some(cause),
            Self::Attempt(cause) => Some(cause),
            Self::IdempotencyInspection(cause) => Some(cause),
        }
    }
}

impl<Schema> WorthQuerySelectedProductOperation<'_, Schema>
where
    Schema: ApplicationSchema,
{
    pub fn prepare_workflow_advance<Capability, Operation, Input, Scope, Spec>(
        &self,
        execution: &worth_execution::ExecutionRequest<'_, '_>,
        installed: &WorthQueryInstalledApplicationWorkflowSpec<Schema, Spec>,
        instance: PublishedWorkflowInstanceRef,
        admission: WorthQueryAdmittedApplicationOperation<Schema, Operation, Input, Scope>,
    ) -> Result<
        PreparedWorkflowAdvance<Schema, Operation, Input, Scope>,
        WorkflowTransitionPreparationDenial,
    >
    where
        Capability: ApplicationCapabilityMarkerIdentity<Schema = Schema> + 'static,
        Operation: ApplicationOperationMarkerIdentity<Schema> + 'static,
        Spec: ApplicationWorkflowSpec<Schema = Schema>,
    {
        self.prepare_workflow_transition::<Capability, Operation, Input, Scope, Spec>(
            execution,
            installed,
            instance,
            admission,
            WorkflowTransitionRequestKind::Advance,
        )
    }

    pub fn prepare_workflow_navigate_back<Capability, Operation, Input, Scope, Spec>(
        &self,
        execution: &worth_execution::ExecutionRequest<'_, '_>,
        installed: &WorthQueryInstalledApplicationWorkflowSpec<Schema, Spec>,
        instance: PublishedWorkflowInstanceRef,
        admission: WorthQueryAdmittedApplicationOperation<Schema, Operation, Input, Scope>,
    ) -> Result<
        PreparedWorkflowAdvance<Schema, Operation, Input, Scope>,
        WorkflowTransitionPreparationDenial,
    >
    where
        Capability: ApplicationCapabilityMarkerIdentity<Schema = Schema> + 'static,
        Operation: ApplicationOperationMarkerIdentity<Schema> + 'static,
        Spec: ApplicationWorkflowSpec<Schema = Schema>,
    {
        self.prepare_workflow_transition::<Capability, Operation, Input, Scope, Spec>(
            execution,
            installed,
            instance,
            admission,
            WorkflowTransitionRequestKind::NavigateBack,
        )
    }

    pub fn prepare_workflow_collect_assessment<Capability, Operation, Input, Scope, Spec>(
        &self,
        execution: &worth_execution::ExecutionRequest<'_, '_>,
        installed: &WorthQueryInstalledApplicationWorkflowSpec<Schema, Spec>,
        instance: PublishedWorkflowInstanceRef,
        node_path: String,
        admission: WorthQueryAdmittedApplicationOperation<Schema, Operation, Input, Scope>,
    ) -> Result<
        PreparedWorkflowAdvance<Schema, Operation, Input, Scope>,
        WorkflowTransitionPreparationDenial,
    >
    where
        Capability: ApplicationCapabilityMarkerIdentity<Schema = Schema> + 'static,
        Operation: ApplicationOperationMarkerIdentity<Schema> + 'static,
        Spec: ApplicationWorkflowSpec<Schema = Schema>,
    {
        self.prepare_workflow_transition::<Capability, Operation, Input, Scope, Spec>(
            execution,
            installed,
            instance,
            admission,
            WorkflowTransitionRequestKind::CollectAssessment { node_path },
        )
    }

    fn prepare_workflow_transition<Capability, Operation, Input, Scope, Spec>(
        &self,
        execution: &worth_execution::ExecutionRequest<'_, '_>,
        installed: &WorthQueryInstalledApplicationWorkflowSpec<Schema, Spec>,
        instance: PublishedWorkflowInstanceRef,
        admission: WorthQueryAdmittedApplicationOperation<Schema, Operation, Input, Scope>,
        request_kind: WorkflowTransitionRequestKind,
    ) -> Result<
        PreparedWorkflowAdvance<Schema, Operation, Input, Scope>,
        WorkflowTransitionPreparationDenial,
    >
    where
        Capability: ApplicationCapabilityMarkerIdentity<Schema = Schema> + 'static,
        Operation: ApplicationOperationMarkerIdentity<Schema> + 'static,
        Spec: ApplicationWorkflowSpec<Schema = Schema>,
    {
        let admitted_time = WorkflowPreparationTime::from_admitted_at(admission.admitted_at());
        let read_set = self.prepare_transition_observation(execution, installed, admission)?;
        workflow_read_set::authorize_advance::<Capability, Spec, _, _, _, _>(&read_set, installed)
            .map_err(WorkflowTransitionPreparationDenial::Attempt)?;
        workflow_read_set::materialize_admitted_workflow_transition::<Spec, _, _, _, _>(
            read_set,
            execution,
            installed,
            instance,
            request_kind,
            &admitted_time,
        )
        .map_err(WorkflowTransitionPreparationDenial::Attempt)
    }
}

#[doc(hidden)]
pub mod advancement {
    pub use super::{actor_denial::*, adapter_body::*, adapter_commit::*, adapter_owner::*, adapter_replay::*};
    pub use super::local_actions::prepare_local_action;
    pub use super::super::actor_context::bind_operation_actor_context;
}
