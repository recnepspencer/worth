use crate::domain_computation::primary_graph::application_attempt::workflow_deadline::{
    WorkflowDeadlineAdmission, WorkflowPreparationTime, deadline_elapsed,
};
pub mod admission;
pub use admission::authorize_advance;
pub mod navigation;
pub mod proposal;
pub(crate) mod timeout;
use super::*;

pub fn materialize_admitted_workflow_transition<Spec, Schema, Operation, Input, Scope>(
    mut reads: WorthQueryCompleteApplicationReadSet<
        Schema,
        Operation,
        Input,
        Scope,
        WorthQueryProjectedApplicationMutation,
    >,
    execution: &worth_execution::ExecutionRequest<'_, '_>,
    installed: &WorthQueryInstalledApplicationWorkflowSpec<Schema, Spec>,
    instance: super::super::PublishedWorkflowInstanceRef,
    request_kind: WorkflowTransitionRequestKind,
    time: &WorkflowPreparationTime,
) -> Result<
    PreparedWorkflowAdvance<Schema, Operation, Input, Scope>,
    WorthQueryApplicationAttemptDenial,
>
where
    Schema: ApplicationSchema,
    Operation: ApplicationOperationMarkerIdentity<Schema> + 'static,
    Spec: ApplicationWorkflowSpec<Schema = Schema>,
{
    if instance.branch() != reads.lease.product().product_branch() {
        return Err(denial(
            WorthQueryApplicationAttemptDenialKind::WorkflowTransitionAffinityMismatch,
            reads.admission.operation(),
        ));
    }
    reads.refuse_ended_workflow_instance(execution, &instance)?;
    let business_action = matches!(
        request_kind,
        WorkflowTransitionRequestKind::LocalAction { .. }
    );
    let layout = reads.lease.layout.workflow().clone();
    let published = super::super::PublishedWorkflowDefinitionRef::retained(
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
        super::super::workflow_instance_observation::observe_workflow_instance(execution,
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
            super::super::workflow_instance_observation::WorkflowInstanceObservationPurpose::Advance,
        )
    })?;
    let deadline = reads.bind_workflow_deadline(
        execution, time, &layout, instance.entity_id(), observed.live_membership.is_some(),
    );
    let refused = match deadline {
        Ok(WorkflowDeadlineAdmission::Open) => None,
        Ok(WorkflowDeadlineAdmission::Elapsed) => {
            let prepared = timeout::prepare(
                &mut reads, execution, (&layout, &compiled), instance.entity_id(), &mut observed, facts,
            )?;
            return Ok(refuse_after_replay(reads, &layout, instance.entity_id(), request_kind,
                observed.replays, deadline_elapsed()).with_deadline(Some(prepared)));
        }
        Ok(WorkflowDeadlineAdmission::Latched) => Some(deadline_elapsed()),
        Err(cause) => Some(cause),
    };
    if let Some(refused) = refused {
        return Ok(refuse_after_replay(reads, &layout, instance.entity_id(), request_kind,
            observed.replays, refused));
    }
    let (live_membership, retire_live_membership) = match observed.live_membership {
        Some(membership) => (membership, true),
        None => {
            if business_action {
                return Err(denial(
                    WorthQueryApplicationAttemptDenialKind::WorkflowTransitionAlreadySettled,
                    "settled workflow has no live business action",
                ));
            }
            if matches!(request_kind, WorkflowTransitionRequestKind::NavigateBack) {
                return Ok(reads.navigation_replay_denial(
                    &layout,
                    instance.entity_id(),
                    std::mem::take(&mut observed.replays),
                    denial(
                        WorthQueryApplicationAttemptDenialKind::WorkflowTransitionAlreadySettled,
                        "settled workflow instance cannot navigate Back",
                    ),
                ));
            }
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
            let (settled_index, _) = observed
                .transitions
                .iter()
                .enumerate()
                .max_by_key(|(_, transition)| transition.settlement.occurrence())
                .ok_or_else(|| denial(
                    WorthQueryApplicationAttemptDenialKind::WorkflowTransitionAlreadySettled,
                    "settled workflow instance has no exact transition",
                ))?;
            let settled = observed.transitions.remove(settled_index);
            let selected = select_terminal_transition(
                &compiled,
                instance.entity_id(),
                &observed.progress_basis,
            )?;
            if !selected.matches_settlement(settled.settlement) {
                return Err(denial(
                    WorthQueryApplicationAttemptDenialKind::WorkflowTransitionAffinityMismatch,
                    "settled workflow transition does not close the compiled terminal head",
                ));
            }
            let replay_probe_identity = *selected.identity_bytes();
            // A settled instance holds no live membership, so the check passes.
            let allowance = observed.ensure_step_left()?;
            let (membership, mut settlement_facts) =
                reads.lease.handle().with_runtime(execution, |runtime| {
                    super::super::workflow_instance_observation::recover_settled_live_membership(
                        execution,
                        runtime,
                        reads.lease.snapshot(),
                        &layout,
                        settled.entity,
                        selected.identity(),
                        selected.occurrence(),
                    )
                })?;
            observed.facts.append(&mut settlement_facts);
            facts.append(&mut observed.facts);
            let replays = publication::PreparedWorkflowTransitionReplays::retained(std::mem::take(
                &mut observed.replays,
            ));
            return reads
                .materialize_terminal_transition(
                    &layout, compiled, instance, selected, membership, false, facts, allowance,
                )
                .map(|prepared| {
                    prepared.with_replays(replays.with_probe_identity(replay_probe_identity))
                });
        }
    };
    let allowance = match observed.ensure_step_left() {
        Ok(allowance) => allowance,
        Err(refused) => return Ok(refuse_after_replay(
            reads, &layout, instance.entity_id(), request_kind, observed.replays, refused,
        )),
    };
    let proposal = if matches!(request_kind, WorkflowTransitionRequestKind::Advance) {
        crate::domain_computation::primary_graph::workflow::instance::select_current_proposal_need(
            &compiled,
            &observed.progress_basis,
        )?
    } else {
        None
    };
    if let Some(proposal) = proposal {
        return Ok(reads.await_proposal(&layout, instance.entity_id(), proposal, &mut observed));
    }
    if let WorkflowTransitionRequestKind::LocalAction {
        kind,
        requested,
        input_identity,
        completion,
    } = &request_kind
    {
        return reads.materialize_observed_local_action(
            execution,
            &layout,
            &compiled,
            instance,
            &mut observed,
            requested,
            maximum_transitions,
            super::local_actions::LocalActionDescriptor::new(installed, *kind),
            live_membership,
            facts,
            *input_identity,
            allowance,
            completion.as_ref(),
        );
    }
    if matches!(request_kind, WorkflowTransitionRequestKind::NavigateBack) {
        return reads.materialize_observed_navigation_back(
            execution,
            &layout,
            compiled,
            instance,
            &mut observed,
            live_membership,
            facts,
            allowance,
        );
    }
    let selection = match request_kind {
        WorkflowTransitionRequestKind::Advance => {
            select_current_transition(&compiled, instance.entity_id(), &observed.progress_basis)
        }
        WorkflowTransitionRequestKind::CollectAssessment { ref node_path } => {
            select_assessment_collection(
                &compiled,
                instance.entity_id(),
                &observed.progress_basis,
                node_path,
            )
        }
        WorkflowTransitionRequestKind::NavigateBack => unreachable!("Back returned above"),
        WorkflowTransitionRequestKind::LocalAction { .. } => {
            unreachable!("local business action returned above")
        }
    };
    let selected = match selection {
        Ok(selected) => selected,
        Err(denial)
            if denial.kind()
                == WorthQueryApplicationAttemptDenialKind::WorkflowTransitionNodeUnsupported
                && matches!(request_kind, WorkflowTransitionRequestKind::Advance) =>
        {
            let replays = publication::PreparedWorkflowTransitionReplays::retained(std::mem::take(
                &mut observed.replays,
            ));
            return Ok(reads.replay_only_denial(&layout, instance.entity_id(), replays, denial));
        }
        Err(denial) => return Err(denial),
    };
    observed.fence_other_owner(
        execution,
        reads.lease.handle(),
        reads.lease.snapshot(),
        &layout,
        instance.entity_id(),
        &compiled,
        Some(&selected),
    )?;
    let replay_probe_identity = *selected.identity_bytes();
    let replays = publication::PreparedWorkflowTransitionReplays::retained(std::mem::take(
        &mut observed.replays,
    ));
    let handoff_facts = matches!(
        selected.kind(),
        SelectedWorkflowTransitionKind::Operation(_)
    )
    .then(|| observed.facts[..observed.handoff_fact_count].to_vec());
    facts.append(&mut observed.facts);
    let prepared = match selected.kind().clone() {
        SelectedWorkflowTransitionKind::AwaitInbound(inbound) => reads
            .materialize_inbound_wait_transition(
                execution,
                &layout,
                compiled,
                instance,
                selected,
                live_membership,
                facts,
                inbound,
                allowance,
            ),
        SelectedWorkflowTransitionKind::Assessment(assessment) => reads
            .materialize_assessment_requirement(
                execution,
                &layout,
                &compiled,
                instance,
                selected,
                live_membership,
                false,
                facts,
                assessment,
                observed.progress_basis.progress(),
                observed.evidence_allowance(installed.resources().maximum_evidence_bytes()),
                allowance,
            ),
        SelectedWorkflowTransitionKind::Condition(condition) => reads
            .materialize_condition_requirement(
                &layout,
                *compiled.program_revision(),
                instance,
                selected,
                live_membership,
                false,
                facts,
                condition,
                allowance,
            ),
        SelectedWorkflowTransitionKind::Approval(approval) => {
            reads.materialize_approval_requirement(&layout, instance, selected, facts, approval)
        }
        SelectedWorkflowTransitionKind::EvidenceJoin(policy) => reads.materialize_evidence_join(
            execution,
            &layout,
            compiled,
            instance,
            selected,
            live_membership,
            facts,
            observed.progress_basis.progress(),
            policy,
            allowance,
        ),
        SelectedWorkflowTransitionKind::Terminal => reads.materialize_terminal_transition(
            &layout,
            compiled,
            instance,
            selected,
            live_membership,
            retire_live_membership,
            facts,
            allowance,
        ),
        SelectedWorkflowTransitionKind::Operation(operation) => reads
            .materialize_operation_requirement(
                execution,
                &layout,
                &compiled,
                instance,
                selected,
                live_membership,
                false,
                facts,
                handoff_facts.ok_or_else(|| denial(
                    WorthQueryApplicationAttemptDenialKind::WorkflowTransitionAffinityMismatch,
                    "operation handoff has no retained facts",
                ))?,
                observed.progress_basis.progress(),
                operation,
                allowance,
            ),
        SelectedWorkflowTransitionKind::NavigationBack => Err(denial(
            WorthQueryApplicationAttemptDenialKind::WorkflowTransitionNodeUnsupported,
            "navigation requires the explicit Back action",
        )),
    }?;
    Ok(prepared.with_replays(replays.with_probe_identity(replay_probe_identity)))
}


fn refuse_after_replay<Schema, Operation, Input, Scope>(
    reads: WorthQueryCompleteApplicationReadSet<Schema, Operation, Input, Scope, WorthQueryProjectedApplicationMutation>,
    layout: &crate::domain_computation::primary_graph::workflow::schema::WorthQueryWorkflowLayout,
    instance: worth_relational::facade::identity::EntityId,
    request: WorkflowTransitionRequestKind,
    retained: crate::domain_computation::primary_graph::workflow::instance::WorkflowTransitionReplayRetention,
    denial: WorthQueryApplicationAttemptDenial,
) -> PreparedWorkflowAdvance<Schema, Operation, Input, Scope>
where
    Schema: ApplicationSchema,
    Operation: ApplicationOperationMarkerIdentity<Schema> + 'static,
{
    if matches!(request, WorkflowTransitionRequestKind::NavigateBack) {
        reads.navigation_replay_denial(layout, instance, retained, denial)
    } else {
        reads.replay_only_denial(
            layout, instance, publication::PreparedWorkflowTransitionReplays::retained(retained), denial,
        )
    }
}
