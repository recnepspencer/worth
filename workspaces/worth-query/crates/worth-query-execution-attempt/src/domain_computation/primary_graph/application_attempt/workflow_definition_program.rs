use crate::domain_computation::primary_graph::application_attempt::effect_program::model::EffectProgramCore;
use crate::domain_computation::primary_graph::workflow::definition::facts::visit_definition_facts;
use crate::domain_computation::primary_graph::workflow::definition::preparation::BoundWorkflowDefinitionContract;
pub mod publication;
use crate::domain_computation::primary_graph::application_attempt::check_request_live;
use worth_query_declaration::facade::{
    application_capability::ApplicationCapabilityMarkerIdentity,
    application_program::ApplicationWorkflowSpec,
    application_schema::ApplicationOperationMarkerIdentity,
};
use worth_query_execution_runtime::facade::ports::ProductBranchLeaseInternalPort as _;
use worth_query_installation::facade::{
    ApplicationSchema, WorthQueryInstalledWorkflowDefinitionParts,
};

use super::{
    WorthQueryApplicationEffectProgram, WorthQueryCompleteApplicationReadSet,
    WorthQueryProjectedApplicationMutation,
};
use worth_query_execution_contracts::facade::WorthQueryApplicationAttemptDenialKind;
use worth_query_execution_runtime::facade::WorthQueryApplicationAttemptDenial;
pub mod intent_identity;
pub mod lineage;
pub mod retirement;

use lineage::select_lineage;
pub use publication::{
    PerformedWorkflowDefinitionPublication, PreparedWorkflowDefinitionPublication,
    PublishedWorkflowDefinitionRef, WorkflowDefinitionExpectedPredecessor,
    WorkflowDefinitionPublicationOutcome,
};

pub fn materialize_workflow_definition_publication<
    Capability,
    Spec,
    Schema,
    Operation,
    Input,
    Scope,
>(
    mut reads: WorthQueryCompleteApplicationReadSet<
        Schema,
        Operation,
        Input,
        Scope,
        WorthQueryProjectedApplicationMutation,
    >,
    execution: &worth_execution::ExecutionRequest<'_, '_>,
    bound: BoundWorkflowDefinitionContract<Schema, Spec>,
    expected_predecessor: WorkflowDefinitionExpectedPredecessor,
) -> Result<
    PreparedWorkflowDefinitionPublication<Schema, Operation, Input, Scope>,
    WorthQueryApplicationAttemptDenial,
>
where
    Schema: ApplicationSchema,
    Operation: ApplicationOperationMarkerIdentity<Schema> + 'static,
    Capability: ApplicationCapabilityMarkerIdentity<Schema = Schema> + 'static,
    Spec: ApplicationWorkflowSpec<Schema = Schema>,
{
    if !bound.belongs_to_branch(reads.lease.product().product_branch())
        || !bound.belongs_to_occurrence(reads.lease.product())
        || !expected_predecessor.belongs_to_branch(reads.lease.product().product_branch())
    {
        return Err(denial(
            WorthQueryApplicationAttemptDenialKind::WorkflowDefinitionAffinityMismatch,
            reads.admission.operation(),
        ));
    }
    if !bound
        .contract
        .authoring_binding_matches::<Capability, Operation>()
        || reads.admission.installed_capability_identity()
            != Some(*bound.contract.authoring_capability_identity_bytes())
    {
        return Err(denial(
            WorthQueryApplicationAttemptDenialKind::WorkflowDefinitionAuthorityMismatch,
            reads.admission.operation(),
        ));
    }

    let layout = reads.lease.layout.workflow().clone();
    let basis = reads.lease.product().relational_basis();
    let def_id = bound.contract.definition().identity().as_str();
    let lineage = reads.lease.handle().with_runtime(execution, |runtime| {
        crate::domain_computation::primary_graph::index_currency::ensure_selected_field_indexes_admitted(
            execution,
            runtime,
            basis,
            &[layout.lineage.identity_index_id],
        )
        .map_err(|stop| match stop {
            crate::domain_computation::primary_graph::index_currency::SelectedFieldIndexAdmissionStop::Admission(
                worth_relational::facade::mvcc::CompanionPreflightStop::Execution(cause),
            ) => WorthQueryApplicationAttemptDenial::relational_read_stopped(cause, def_id),
            _ => lineage::lineage_denial(def_id),
        })?;
        select_lineage::<Spec>(
            runtime,
            execution,
            reads.lease.snapshot(),
            &layout,
            bound.contract.definition(),
            &expected_predecessor,
        )
    })?;
    check_request_live(
        reads.admission.publication_request(),
        reads.admission.operation(),
    )?;
    reads.append_completed_facts(
        lineage.facts,
        worth_execution::ExecutionAllocationPolicy::SystemAllocation,
    )?;

    let program_revision = *bound.contract.program_revision();
    let WorthQueryInstalledWorkflowDefinitionParts {
        definition,
        assessment_bindings,
        condition_bindings,
        approval_bindings,
    } = bound.contract.into_definition();
    let content_identity = definition.content_identity().clone();
    let workflow_intent_identity = intent_identity::workflow_definition_intent_identity::<Spec>(
        definition.identity().as_str(),
        &content_identity,
        &program_revision,
        reads.lease.product().product_branch(),
        &expected_predecessor,
        &assessment_bindings,
        &condition_bindings,
        &approval_bindings,
    )
    .map_err(|()| {
        denial(
            WorthQueryApplicationAttemptDenialKind::WorkflowDefinitionIntentIdentityUnavailable,
            definition.identity().as_str(),
        )
    })?;
    let mut effects = Vec::new();
    visit_definition_facts(
        &layout,
        &program_revision,
        &definition,
        &assessment_bindings,
        &condition_bindings,
        &approval_bindings,
        lineage.target,
        |effect| {
            effects.push(effect);
            Ok::<(), WorthQueryApplicationAttemptDenial>(())
        },
    )?;

    let program = WorthQueryApplicationEffectProgram {
        savepoint_transaction: None,
        synchronous_outputs: Vec::new(),
        authored_stages: Vec::new(),
        producer_round_limits: crate::domain_computation::primary_graph::application_contribution::producer::synchronous_outputs::default_producer_round_bounds(),
        read_set: reads,
        inbound_completion: None,

        core: EffectProgramCore {
            effects,
            conditional_definition: None,
            effect_posture: crate::domain_computation::provider_session::WorthQueryApplicationEffectPosture::Platform,
            persistent_names: Default::default(),
            output_correspondence: Default::default(),
            retain_output_demand_observation: false,
            retain_client_observation: false,
            producer_required_invariants: &[],
            output_currentness_facts: None,
            content_attachments: Default::default(),
        },
    };
    Ok(PreparedWorkflowDefinitionPublication {
        program,
        program_revision,
        content_identity,
        content_identity_locator: layout.definition.content_identity.clone(),
        workflow_intent_identity,
    })
}

fn denial(
    kind: WorthQueryApplicationAttemptDenialKind,
    subject: impl Into<String>,
) -> WorthQueryApplicationAttemptDenial {
    WorthQueryApplicationAttemptDenial::new(kind, subject)
}
