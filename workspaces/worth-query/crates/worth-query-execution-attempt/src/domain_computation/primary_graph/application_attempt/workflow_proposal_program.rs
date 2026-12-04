use super::workflow_transition_program::{advance::timeout, publication::PreparedWorkflowDeadline};
use crate::domain_computation::primary_graph::application_attempt::check_request_live;
use crate::domain_computation::primary_graph::application_attempt::effect_program::model::EffectProgramCore;
use crate::domain_computation::primary_graph::application_attempt::workflow_deadline::{
    deadline_elapsed, WorkflowDeadlineAdmission, WorkflowPreparationTime,
};
use worth_query_declaration::facade::{
    application_program::ApplicationWorkflowSpec,
    application_schema::{ApplicationOperationMarkerIdentity, ApplicationStructuredValueBinding},
};
use worth_query_installation::facade::{
    ApplicationSchema, WorthQueryInstalledApplicationWorkflowSpec,
};

use super::{
    WorthQueryApplicationEffectProgram, WorthQueryApplicationObservedFact,
    WorthQueryCompleteApplicationReadSet, WorthQueryProjectedApplicationMutation,
};
use crate::domain_computation::primary_graph::workflow::{
    definition::{reconstruct_compiled_definition, WorkflowDefinitionCompilationPosture},
    instance::{
        admit_workflow_transition, select_proposal_replay_transition, select_proposal_transition,
    },
    proposal::{
        derive_captured_workflow_proposal, derive_workflow_proposal_context_identity,
        observe_workflow_proposal, visit_workflow_proposal_facts, WorkflowProposalCoverageMeaning,
    },
};
use worth_query_execution_contracts::facade::WorthQueryApplicationAttemptDenialKind;
use worth_query_execution_runtime::facade::WorthQueryApplicationAttemptDenial;

pub fn materialize_workflow_proposal<Spec, Schema, Operation, Input, Scope>(
    mut reads: WorthQueryCompleteApplicationReadSet<
        Schema,
        Operation,
        Input,
        Scope,
        WorthQueryProjectedApplicationMutation,
    >,
    execution: &worth_execution::ExecutionRequest<'_, '_>,
    installed: &WorthQueryInstalledApplicationWorkflowSpec<Schema, Spec>,
    instance: super::PublishedWorkflowInstanceRef,
    input_identity: [u8; 32],
    source_identity: Option<[u8; 32]>,
    mut captured: crate::domain_computation::primary_graph::WorkflowCapturedInputs,
    time: &WorkflowPreparationTime,
) -> Result<
    WorkflowProposalPreparation<Schema, Operation, Input, Scope>,
    WorthQueryApplicationAttemptDenial,
>
where
    Schema: ApplicationSchema,
    Operation: ApplicationOperationMarkerIdentity<Schema> + 'static,
    Spec: ApplicationWorkflowSpec<Schema = Schema>,
{
    if instance.branch() != reads.lease.product().product_branch() {
        return Err(denial("workflow proposal belongs to another branch"));
    }
    if !installed.operation_binding_matches::<Operation>() {
        return Err(WorthQueryApplicationAttemptDenial::new(
            WorthQueryApplicationAttemptDenialKind::WorkflowTransitionAuthorityMismatch,
            Operation::IDENTIFIER,
        ));
    }
    reads.refuse_ended_workflow_instance(execution, &instance)?;
    let input_type = <Operation::InputBinding as ApplicationStructuredValueBinding>::IDENTITY;
    let layout = reads.lease.layout.workflow().clone();
    let published = super::PublishedWorkflowDefinitionRef::retained(
        instance.branch(),
        instance.definition_entity_id(),
        instance.definition_content_identity().clone(),
    );
    let (mut compiled, mut facts) = reconstruct_compiled_definition(
        execution,
        reads.lease.handle(),
        reads.lease.snapshot(),
        &layout,
        &published,
        installed.program_revision(),
        Spec::IDENTITY.as_str(),
        installed.support_identity_bytes(),
        usize::from(installed.resources().maximum_definition_nodes()),
        usize::from(installed.resources().maximum_definition_connections()),
        WorkflowDefinitionCompilationPosture::Retained,
    )?;
    let subject = reads.admission.scope_entity_id();
    let maximum_transitions = usize::try_from(
        installed
            .resources()
            .maximum_retained_transitions_per_instance(),
    )
    .unwrap_or(usize::MAX);
    let mut observed = reads.lease.handle().with_runtime(execution, |runtime| {
        super::workflow_instance_observation::observe_workflow_instance(
            execution,
            reads.lease.handle(),
            runtime,
            reads.lease.snapshot(),
            &layout,
            &instance,
            subject,
            compiled.lineage(),
            &mut compiled,
            maximum_transitions,
            installed.resources().history_reconstruction_budget(),
            super::workflow_instance_observation::WorkflowInstanceObservationPurpose::Advance,
        )
    })?;
    match reads.bind_workflow_deadline(
        execution,
        time,
        &layout,
        instance.entity_id(),
        observed.live_membership.is_some(),
    )? {
        WorkflowDeadlineAdmission::Open => {}
        WorkflowDeadlineAdmission::Latched => return Err(deadline_elapsed()),
        WorkflowDeadlineAdmission::Elapsed => {
            let deadline = timeout::prepare(
                &mut reads,
                execution,
                (&layout, &compiled),
                instance.entity_id(),
                &mut observed,
                facts,
            )?;
            return Ok(WorkflowProposalPreparation::Deadline { reads, deadline });
        }
    }
    let Some(live_membership) = observed.live_membership else {
        return Err(denial("workflow proposal instance is already settled"));
    };
    let allowance = observed.ensure_step_left()?;
    let selection = select_proposal_transition(
        &compiled,
        instance.entity_id(),
        &observed.progress_basis,
        Operation::IDENTIFIER,
        input_type.as_str(),
    );
    let (selected, mut replay_facts) = match selection {
        Ok(selected) => (selected, Vec::new()),
        Err(error)
            if error.kind()
                == WorthQueryApplicationAttemptDenialKind::WorkflowTransitionNodeUnsupported =>
        {
            reads.lease.handle().with_runtime(execution, |runtime| {
                observed.ensure_history(
                    execution,
                    reads.lease.handle(),
                    runtime,
                    reads.lease.snapshot(),
                    &layout,
                    instance.entity_id(),
                    maximum_transitions,
                    &compiled,
                )
            })?;
            reads.recover_proposal_replay(
                execution,
                &layout,
                &compiled,
                &observed,
                Operation::IDENTIFIER,
                input_type.as_str(),
                input_identity,
                source_identity,
                &captured,
            )?
        }
        Err(error) => return Err(error),
    };
    if replay_facts.is_empty() {
        observed.fence_other_owner(
            execution,
            reads.lease.handle(),
            reads.lease.snapshot(),
            &layout,
            instance.entity_id(),
            &compiled,
            None,
        )?;
    }
    let coverages = reads.proposal_coverages(&compiled, selected.node())?;
    captured.validate(&compiled, selected.node()).map_err(|_| {
        denial("captured workflow target inputs do not match the pinned definition")
    })?;
    let mut proposal = derive_captured_workflow_proposal(
        selected.identity(),
        Operation::IDENTIFIER,
        input_type.as_str(),
        input_identity,
        source_identity,
        selected.node_path(),
        coverages,
    crate::domain_computation::primary_graph::workflow::actor::record::WorkflowAdmittedActor::from_admission(&reads.admission).entity(),
    captured.identity,
);
    proposal.captured = captured.targets;
    facts.append(&mut captured.facts);
    let replay = !replay_facts.is_empty();
    facts.append(&mut replay_facts);
    if replay {
        let Some(WorthQueryApplicationObservedFact::WorkflowHistoryBasis { requirement, .. }) =
            observed.facts.iter_mut().find(|fact| {
                matches!(
                    fact,
                    WorthQueryApplicationObservedFact::WorkflowHistoryBasis { .. }
                )
            })
        else {
            return Err(denial(
                "workflow proposal transition capacity fact is unavailable",
            ));
        };
        *requirement = super::fact::WorkflowHistoryRequirement::ReplayOnly;
    }
    facts.extend(observed.facts);
    check_request_live(reads.admission.publication_request(), Operation::IDENTIFIER)?;
    reads.append_completed_facts(
        facts,
        worth_execution::ExecutionAllocationPolicy::SystemAllocation,
    )?;
    let subject = reads.admission.scope_entity_id();
    let admitted = admit_workflow_transition(
        reads,
        selected,
        instance.entity_id(),
        subject,
        live_membership,
        false,
        allowance,
    );
    let mut effects = Vec::new();
    visit_workflow_proposal_facts(&layout, &admitted, &proposal, |effect| {
        effects.push(effect);
        Ok::<(), WorthQueryApplicationAttemptDenial>(())
    })?;

    let progress_update = if replay {
        None
    } else {
        Some(admitted.prepare_progress_update(
            worth_query_declaration::facade::application_program::ApplicationWorkflowControlOutcome::Completed,
            None,
        )?.retaining_captured_inputs(proposal.take_captured_support()?))
    };
    Ok(WorkflowProposalPreparation::Proposal(PreparedWorkflowProposal {
        program: WorthQueryApplicationEffectProgram {
            savepoint_transaction: None,
            synchronous_outputs: Vec::new(),
        authored_stages: Vec::new(),
        producer_round_limits: crate::domain_computation::primary_graph::application_contribution::producer::synchronous_outputs::default_producer_round_bounds(),
            read_set: admitted.into_read_set(),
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
        },
        program_revision: *compiled.program_revision(),
        transition_identity_locator: layout.transition.identity.clone(),
        proposal_identity_locator: layout.proposal.identity.clone(),
        proposal_node_path_locator: layout.proposal.node_path.clone(),
        proposal_context_identity: derive_workflow_proposal_context_identity(
            instance.entity_id(),
        ),
        instance,
        operation: Operation::IDENTIFIER.to_owned(),
        input_type: input_type.as_str().to_owned(),
        input_identity,
        source_identity,
        captured_identity: captured.identity,
        progress_update,
    }))
}

impl<Schema, Operation, Input, Scope>
    WorthQueryCompleteApplicationReadSet<
        Schema,
        Operation,
        Input,
        Scope,
        WorthQueryProjectedApplicationMutation,
    >
where
    Schema: ApplicationSchema,
    Operation: ApplicationOperationMarkerIdentity<Schema> + 'static,
{
    #[allow(clippy::too_many_arguments)]
    fn proposal_coverages(
        &self,
        compiled: &crate::domain_computation::primary_graph::workflow::definition::CompiledWorkflowDefinition,
        proposal_node: worth_relational::facade::identity::EntityId,
    ) -> Result<Vec<WorkflowProposalCoverageMeaning>, WorthQueryApplicationAttemptDenial> {
        compiled
            .proposal_coverage_selectors(proposal_node)
            .map_err(|_| denial("workflow proposal coverage targets are invalid"))?
            .into_iter()
            .map(|selector| {
                self.admission
                    .workflow_subject(&selector)
                    .map(|subject| WorkflowProposalCoverageMeaning::new(selector, subject))
                    .ok_or_else(|| {
                        denial("workflow proposal subject is absent from admitted capability scope")
                    })
            })
            .collect()
    }
}

fn denial(subject: &str) -> WorthQueryApplicationAttemptDenial {
    WorthQueryApplicationAttemptDenial::new(
        WorthQueryApplicationAttemptDenialKind::WorkflowTransitionAffinityMismatch,
        subject,
    )
}

pub mod publication;
pub use publication::reference::PublishedWorkflowProposalRef;

pub use publication::PreparedWorkflowProposal;

pub use publication::observe_read_only_proposal;

pub enum WorkflowProposalPreparation<Schema, Operation, Input, Scope> {
    Proposal(PreparedWorkflowProposal<Schema, Operation, Input, Scope>),
    Deadline {
        reads: WorthQueryCompleteApplicationReadSet<
            Schema,
            Operation,
            Input,
            Scope,
            WorthQueryProjectedApplicationMutation,
        >,
        deadline: PreparedWorkflowDeadline,
    },
}

mod replay;
