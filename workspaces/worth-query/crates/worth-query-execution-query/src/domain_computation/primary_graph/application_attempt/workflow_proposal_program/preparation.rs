use worth_query_execution_attempt::facade::ports::AdmittedOperationExecutionPort as _;
use crate::domain_computation::authorization::WorthQueryOperationAuthorizationRefusalKind as AuthorizationRefusal;
use crate::domain_computation::primary_graph::application_attempt::workflow_deadline::WorkflowPreparationTime;
use crate::domain_computation::primary_graph::WorthQueryAdvancementDenialCommitExt as _;
use worth_query_execution_runtime::facade::request_execution::WorthQueryAdvancementPhase;
use worth_query_declaration::facade::{
    application_program::ApplicationWorkflowSpec,
    application_schema::ApplicationOperationMarkerIdentity,
};
use worth_query_execution_attempt::facade::ports::workflow_read_set;
use worth_query_execution_attempt::facade::domain_computation::primary_graph::application_attempt::workflow_proposal_program::WorkflowProposalPreparation;
use worth_query_execution_attempt::facade::ports::AdmittedOperationExecutionPort as _;
use worth_query_execution_attempt::facade::ports::ProjectedReadSetInternalPort as _;
use worth_query_execution_attempt::facade::ports::{
    CompleteReadSetInternalPort as _, EffectProgramInternalPort as _,
};
use worth_query_execution_runtime::facade::ports::AdvancementPhaseInternalPort as _;
use worth_query_execution_runtime::facade::ports::ProductBranchLeaseInternalPort as _;
use worth_query_installation::facade::{ApplicationSchema, WorthQueryInstalledApplicationWorkflowSpec};

use super::{PreparedWorkflowProposal, WorkflowProposalOutcome};
use crate::domain_computation::primary_graph::{
    PublishedWorkflowInstanceRef, WorthQueryAdmittedApplicationOperation,
    WorthQueryApplicationAttemptDenial, WorthQueryApplicationIdempotencyBinding,
    WorthQueryApplicationIdempotencyResolutionDenial, WorthQueryOperationProjectionDenial,
    WorthQuerySelectedProductOperation,
};

/// Why a workflow proposal could not bind to the branch's program: the installed spec
/// belongs to another schema, the adopted program could not be inspected, the branch runs
/// another program revision, or the branch advanced between selection and read-set
/// assembly.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum WorkflowProposalBindingDenial {
    ForeignSchema,
    SelectedProgramUnavailable,
    ProgramRevisionChanged,
    SelectedOccurrenceChanged,
}

/// Why a workflow proposal did not prepare.
#[derive(Debug)]
pub enum WorkflowProposalPreparationDenial {
    Binding(WorkflowProposalBindingDenial),
    Projection(WorthQueryOperationProjectionDenial),
    Attempt(WorthQueryApplicationAttemptDenial),
    DeadlinePublication(
        Box<crate::domain_computation::primary_graph::WorthQueryApplicationUncommitted>,
    ),
}

impl std::fmt::Display for WorkflowProposalBindingDenial {
    fn fmt(&self, formatter: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        formatter.write_str(match self {
            Self::ForeignSchema => "The workflow proposal belongs to another schema.",
            Self::SelectedProgramUnavailable => "The selected workflow program is unavailable.",
            Self::ProgramRevisionChanged => "The workflow program revision changed.",
            Self::SelectedOccurrenceChanged => "The selected workflow occurrence changed.",
        })
    }
}

impl std::error::Error for WorkflowProposalBindingDenial {
    fn source(&self) -> Option<&(dyn std::error::Error + 'static)> {
        None
    }
}

impl std::fmt::Display for WorkflowProposalPreparationDenial {
    fn fmt(&self, formatter: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::Binding(denial) => denial.fmt(formatter),
            Self::Projection(denial) => denial.fmt(formatter),
            Self::Attempt(denial) => denial.fmt(formatter),
            Self::DeadlinePublication(_) => {
                formatter.write_str("The workflow deadline publication did not settle.")
            }
        }
    }
}

impl std::error::Error for WorkflowProposalPreparationDenial {
    fn source(&self) -> Option<&(dyn std::error::Error + 'static)> {
        match self {
            Self::Binding(cause) => Some(cause),
            Self::Projection(cause) => Some(cause),
            Self::Attempt(cause) => Some(cause),
            Self::DeadlinePublication(_) => None,
        }
    }
}

impl<Schema> WorthQuerySelectedProductOperation<'_, Schema>
where
    Schema: ApplicationSchema,
{
    #[allow(clippy::too_many_arguments)]
    fn prepare_workflow_proposal<Operation, Input, Scope, Spec>(
        &self,
        execution: &worth_execution::ExecutionRequest<'_, '_>,
        installed: &WorthQueryInstalledApplicationWorkflowSpec<Schema, Spec>,
        instance: PublishedWorkflowInstanceRef,
        admission: WorthQueryAdmittedApplicationOperation<Schema, Operation, Input, Scope>,
        input_identity: [u8; 32],
        source_identity: Option<[u8; 32]>,
        captured: crate::domain_computation::primary_graph::WorkflowCapturedInputs,
    ) -> Result<
        WorkflowProposalPreparation<Schema, Operation, Input, Scope>,
        WorkflowProposalPreparationDenial,
    >
    where
        Operation: ApplicationOperationMarkerIdentity<Schema> + 'static,
        Spec: ApplicationWorkflowSpec<Schema = Schema>,
    {
        if installed.schema_binding() != &self.application().installed_schema().binding_identity() {
            return Err(WorkflowProposalPreparationDenial::Binding(
                WorkflowProposalBindingDenial::ForeignSchema,
            ));
        }
        let selected = self.inspect_selected_program().map_err(|_| {
            WorkflowProposalPreparationDenial::Binding(
                WorkflowProposalBindingDenial::SelectedProgramUnavailable,
            )
        })?;
        if selected.revision() != installed.program_revision() {
            return Err(WorkflowProposalPreparationDenial::Binding(
                WorkflowProposalBindingDenial::ProgramRevisionChanged,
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
            .map_err(WorkflowProposalPreparationDenial::Projection)?
            .into_parts();
        let admitted_time = WorkflowPreparationTime::from_admitted_at(admission.admitted_at());
        let read_set = self
            .application()
            .begin_projected_application_read_attempt_with_request(
                execution,
                admission,
                projection,
                worth_execution::ExecutionAllocationPolicy::SystemAllocation,
            )
            .map_err(WorkflowProposalPreparationDenial::Attempt)?
            .complete_projected_dependencies_with_request(
                execution,
                crate::facade::runtime::ExecutionAllocationPolicy::SystemAllocation,
            )
            .map_err(WorkflowProposalPreparationDenial::Attempt)?;
        if selected_occurrence
            != crate::basis::WorthQueryProductBranchReadIdentity::from_observation(
                read_set.lease().product().observation(),
            )
        {
            return Err(WorkflowProposalPreparationDenial::Binding(
                WorkflowProposalBindingDenial::SelectedOccurrenceChanged,
            ));
        }
        workflow_read_set::materialize_workflow_proposal(
            read_set,
            execution,
            installed,
            instance,
            input_identity,
            source_identity,
            captured,
            &admitted_time,
        )
        .map_err(WorkflowProposalPreparationDenial::Attempt)
    }
}

#[doc(hidden)]
pub struct WorthQueryWorkflowProposalAdapter;

impl WorthQueryWorkflowProposalAdapter {
    pub fn resolve_replay<Schema, Operation, Input, Scope>(
        phase: &worth_query_execution_runtime::facade::request_execution::WorthQueryAdvancementPhase<'_>,
        runtime: &dyn crate::ports::ApplicationRuntimeRef<Schema>,
        admission: &WorthQueryAdmittedApplicationOperation<Schema, Operation, Input, Scope>,
        idempotency: WorthQueryApplicationIdempotencyBinding,
        instance: PublishedWorkflowInstanceRef,
    ) -> Result<Option<WorkflowProposalOutcome>, WorthQueryApplicationIdempotencyResolutionDenial>
    where
        Schema: ApplicationSchema,
        Operation: ApplicationOperationMarkerIdentity<Schema> + 'static,
        Input: Clone + Send + Sync + 'static,
    {
        let runtime = runtime.runtime_inner();

        Self::resolve_replay_with_inputs(
            phase,
            runtime,
            admission,
            idempotency,
            instance,
            &crate::domain_computation::primary_graph::WorkflowCapturedInputs::empty(),
        )
    }

    pub fn resolve_replay_with_inputs<Schema, Operation, Input, Scope>(
        phase: &WorthQueryAdvancementPhase<'_>,
        runtime: &dyn crate::ports::ApplicationRuntimeRef<Schema>,
        admission: &WorthQueryAdmittedApplicationOperation<Schema, Operation, Input, Scope>,
        idempotency: WorthQueryApplicationIdempotencyBinding,
        instance: PublishedWorkflowInstanceRef,
        captured: &crate::domain_computation::primary_graph::WorkflowCapturedInputs,
    ) -> Result<Option<WorkflowProposalOutcome>, WorthQueryApplicationIdempotencyResolutionDenial>
    where
        Schema: ApplicationSchema,
        Operation: ApplicationOperationMarkerIdentity<Schema> + 'static,
        Input: Clone + Send + Sync + 'static,
    {
        let runtime = runtime.runtime_inner();

        let idempotency = idempotency.bind_workflow_captured_inputs(captured.identity);
        let phase_request = match phase.execution_request_for(&runtime.runtime.product_runtime) {
            Ok(request) => request,
            Err(_) => return Err(crate::domain_computation::primary_graph::WorthQueryApplicationIdempotencyResolutionDenial::from_authorization(crate::domain_computation::primary_graph::WorthQueryOperationAuthorizationDenial::new(crate::domain_computation::primary_graph::WorthQueryOperationAuthorizationDenialKind::Refused(AuthorizationRefusal::ForeignPhase), "workflow-phase"))),
        };
        let execution = &phase_request;

        runtime.resolve_workflow_proposal_replay(execution, admission, idempotency, instance)
    }

    #[allow(clippy::too_many_arguments)]
    pub fn prepare<Schema, Operation, Input, Scope, Spec>(
        phase: &worth_query_execution_runtime::facade::request_execution::WorthQueryAdvancementPhase<'_>,
        selected: &dyn crate::ports::SelectedProductOperationRef<'_, Schema>,
        installed: &WorthQueryInstalledApplicationWorkflowSpec<Schema, Spec>,
        instance: PublishedWorkflowInstanceRef,
        admission: WorthQueryAdmittedApplicationOperation<Schema, Operation, Input, Scope>,
        idempotency: &WorthQueryApplicationIdempotencyBinding,
    ) -> Result<
        PreparedWorkflowProposal<Schema, Operation, Input, Scope>,
        WorkflowProposalPreparationDenial,
    >
    where
        Schema: ApplicationSchema,
        Operation: ApplicationOperationMarkerIdentity<Schema> + 'static,
        Input: Clone + Send + Sync + 'static,
        Spec: ApplicationWorkflowSpec<Schema = Schema>,
    {
        let selected = selected.selected_inner();

        Self::prepare_with_inputs(
            phase,
            selected,
            installed,
            instance,
            admission,
            idempotency,
            crate::domain_computation::primary_graph::WorkflowCapturedInputs::empty(),
        )
    }

    #[allow(clippy::too_many_arguments)]
    pub fn prepare_with_inputs<Schema, Operation, Input, Scope, Spec>(
        phase: &WorthQueryAdvancementPhase<'_>,
        selected: &dyn crate::ports::SelectedProductOperationRef<'_, Schema>,
        installed: &WorthQueryInstalledApplicationWorkflowSpec<Schema, Spec>,
        instance: PublishedWorkflowInstanceRef,
        admission: WorthQueryAdmittedApplicationOperation<Schema, Operation, Input, Scope>,
        idempotency: &WorthQueryApplicationIdempotencyBinding,
        captured: crate::domain_computation::primary_graph::WorkflowCapturedInputs,
    ) -> Result<
        PreparedWorkflowProposal<Schema, Operation, Input, Scope>,
        WorkflowProposalPreparationDenial,
    >
    where
        Schema: ApplicationSchema,
        Operation: ApplicationOperationMarkerIdentity<Schema> + 'static,
        Input: Clone + Send + Sync + 'static,
        Spec: ApplicationWorkflowSpec<Schema = Schema>,
    {
        let selected = selected.selected_inner();

        let phase_request = match phase.execution_request_for(&selected.application().runtime.product_runtime) {
            Ok(request) => request,
            Err(_) => return Err(WorkflowProposalPreparationDenial::Attempt(crate::domain_computation::primary_graph::WorthQueryApplicationAttemptDenial::new(crate::domain_computation::primary_graph::WorthQueryApplicationAttemptDenialKind::ForeignPhase, "workflow-phase"))),
        };
        let execution = &phase_request;

        match selected.prepare_workflow_proposal(
            execution,
            installed,
            instance,
            admission,
            *idempotency.intent_identity(),
            idempotency.source_identity(),
            captured,
        )? {
            WorkflowProposalPreparation::Proposal(prepared) => Ok(prepared),
            WorkflowProposalPreparation::Deadline { reads, deadline } => {
                selected
                    .application()
                    .commit_workflow_deadline(execution, phase, reads, deadline, *idempotency)
                    .map_err(|cause| {
                        WorkflowProposalPreparationDenial::DeadlinePublication(Box::new(cause))
                    })?;
                Err(WorkflowProposalPreparationDenial::Attempt(WorthQueryApplicationAttemptDenial::new(
                    crate::domain_computation::primary_graph::WorthQueryApplicationAttemptDenialKind::WorkflowInstanceDeadlineElapsed,
                    "workflow instance total deadline has elapsed",
                )))
            }
        }
    }

    pub fn compare_and_commit<Schema, Operation, Input, Scope>(
        phase: &WorthQueryAdvancementPhase<'_>,

        runtime: &dyn crate::ports::ApplicationRuntimeRef<Schema>,
        prepared: PreparedWorkflowProposal<Schema, Operation, Input, Scope>,
        idempotency: WorthQueryApplicationIdempotencyBinding,
    ) -> WorkflowProposalOutcome
    where
        Schema: ApplicationSchema,
        Operation: 'static,
        Input: Clone + Send + Sync + 'static,
    {
        let runtime = runtime.runtime_inner();

        let phase_request = match phase.execution_request_for(&runtime.runtime.product_runtime) {
            Ok(request) => request,
            Err(cause) => {
                return WorkflowProposalOutcome::Application(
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

        runtime.compare_and_commit_workflow_proposal(execution, phase, prepared, idempotency)
    }
}
