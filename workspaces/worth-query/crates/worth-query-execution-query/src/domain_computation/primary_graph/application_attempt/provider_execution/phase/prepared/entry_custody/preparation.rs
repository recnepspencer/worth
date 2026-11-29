use super::*;
use worth_query_execution_runtime::facade::ports::AdvancementPhaseInternalPort as _;
use worth_query_execution_runtime::facade::ports::ProductBranchLeaseInternalPort as _;

pub fn prepare_application_commit<Schema, Operation, Input, Scope>(
    execution: &worth_execution::ExecutionRequest<'_, '_>,
    request: WorthQueryApplicationCommitPreparationRequest<
        '_,
        '_,
        '_,
        Schema,
        Operation,
        Input,
        Scope,
    >,
) -> WorthQueryApplicationCommitPreparation<Schema, Operation, Input, Scope>
where
    Schema: ApplicationSchema,
    Input: Clone + Send + Sync + 'static,
{
    let WorthQueryApplicationCommitPreparationRequest {
        coordination,
        entry,
        idempotency,
        elevation_currentness,
        aftermath_causality,
    } = request;
    use worth_query_execution_attempt::facade::ports::{
        CompleteReadSetInternalPort as _, CompleteReadSetParts, EffectProgramInternalPort as _,
        EffectProgramParts,
    };
    let (core, _) = entry.program.read_set().admission().reentry_parts();
    if let Err(outcome) = entry
        .application
        .runtime
        .validate_commit_lapse_in_advancement(entry.phase, core)
    {
        return terminal(outcome.into_outcome());
    }
    let CurrentCommitProgram {
        application,
        mut program,
        phase,
    } = entry;
    let savepoint_transaction = program.take_savepoint_transaction();
    let EffectProgramParts {
        synchronous_outputs,
        authored_stages,
        producer_round_limits,
        read_set,
        mut effects,
        content_attachments,
        conditional_definition,
        effect_posture,
        output_correspondence,
        persistent_names,
        retain_output_demand_observation,
        retain_client_observation,
        producer_required_invariants,
        inbound_completion,
        output_currentness_facts,
    } = program.into_parts();
    let read_set: CompleteReadSetParts<_, _, _, _, _> = read_set.into_parts();
    let workflow_settlement = read_set.workflow_authority_binding;
    let body_external_emission = read_set.body_external_emission;
    let workflow_deadline = read_set.workflow_deadline;
    let new_commit_refusal = read_set.new_commit_refusal;
    let signed_creation = read_set.signed_creation;
    let mut mutation_proof = read_set.mutation_handler_binding;
    let mut coupled_outputs = aftermath_causality
        .as_ref()
        .and_then(|causality| {
            causality
                .prepared_correction()
                .capture_coupled_outputs(execution)
        })
        .unwrap_or_else(|| {
            mutation_proof
                .as_mut()
                .map(|proof| std::mem::take(&mut proof.coupled_outputs))
                .unwrap_or_default()
        });
    if !authored_stages.is_empty() {
        let stages: Vec<
            crate::domain_computation::primary_graph::application_contribution::authored_edit::CapturedAuthoredEditStage<Schema>,
        > = authored_stages
            .into_iter()
            .map(|stage| {
                *stage
                    .downcast::<crate::domain_computation::primary_graph::application_contribution::authored_edit::CapturedAuthoredEditStage<Schema>>()
                    .ok()
                    .expect("same-schema authored stage capture")
            })
            .collect();
        coupled_outputs.authored_stages = Some(Box::new(stages));
    }
    coupled_outputs.synchronous = synchronous_outputs;
    coupled_outputs.round_limits = producer_round_limits;
    let workflow_approval_authority = workflow_settlement
        .as_ref()
        .and_then(|binding| binding.approval_authority.clone());
    let mut admission = {
        let backing = read_set.admission;
        *backing
    };
    drop(read_set._admission_memory);
    if admission.allowed_graph_contract().body().is_some()
        && mutation_proof.is_none()
        && read_set.local_action_settlement.is_none()
    {
        return terminal(WorthQueryApplicationCommitOutcome::Denied(
            WorthQueryApplicationCommitDenial::operation_body_execution_required(),
        ));
    }
    let required_output_demand = admission.take_required_output_demand();
    let preimage_demand = installed_preimage_demand(admission.allowed_graph_contract().aftermath());
    let idempotency =
        bind_commit_idempotency(&admission, conditional_definition.as_ref(), idempotency);
    if let Some(denial) = read_set.local_action_settlement.as_ref().and_then(|proof| {
        proof.refusal(
            &idempotency,
            effect_posture,
            mutation_proof.is_some() || workflow_settlement.is_some(),
        )
    }) {
        return terminal(WorthQueryApplicationCommitOutcome::Denied(denial));
    }
    if let Some(denial) = mutation_proof
        .as_ref()
        .and_then(|proof| proof.refusal(&idempotency))
    {
        return terminal(WorthQueryApplicationCommitOutcome::Denied(denial));
    }
    if !read_set.effect_routes.matches_body(&read_set.facts) {
        return terminal(denied(DenialStage::DecisionReadSet));
    }
    if let Err(outcome) = validate_operation_currentness(&admission) {
        return terminal(outcome);
    }
    let current_product = match select_current_product(application, read_set.lease.product()) {
        Ok(product) => product,
        Err(outcome) => return terminal(outcome),
    };
    if idempotency.authored_stage_identity().is_none()
        && let Some(outcome) = resolve_retained_idempotency(
            execution,
            application,
            &mut admission,
            &current_product,
            idempotency,
            aftermath_causality.as_ref(),
            coordination,
        )
    {
        return terminal(outcome);
    }
    // Only a fresh key reaches the Bridge basis of its conditional definition.
    let conditional_definition = match conditional_definition
        .map(crate::domain_computation::primary_graph::WorthQueryAdmittedApplicationConditionalDefinition::check)
        .transpose()
    {
        Ok(checked) => checked,
        Err(cause) => {
            return terminal(WorthQueryApplicationCommitOutcome::Denied(
                WorthQueryApplicationCommitDenial::conditional_definition_basis(&cause),
            ))
        }
    };
    if let Some(denial) = new_commit_refusal {
        return terminal(WorthQueryApplicationCommitOutcome::Denied(
            WorthQueryApplicationCommitDenial::workflow_settlement_denied(&denial),
        ));
    }
    // Ordinary and advanced publication require native birth proof. Migration
    // rejects enrollment separately; recorded outcomes resolved above.
    if let Err(denial) = crate::domain_computation::primary_graph::application_attempt::workflow_instance_program::guard_birth(
        admission.allowed_graph_contract().body().and_then(|body| body.creation()).and_then(|creation| creation.enrollment()),
        read_set.workflow_birth_binding.as_ref(), mutation_proof.as_ref(), &idempotency,
    ) {
        return terminal(WorthQueryApplicationCommitOutcome::Denied(denial));
    }
    if let Err(denial) = crate::domain_computation::primary_graph::application_attempt::workflow_instance_program::guard_succession(
        admission.allowed_graph_contract().body().and_then(|body| body.succession()),
        read_set.workflow_succession_binding.as_ref(), mutation_proof.as_ref(), &idempotency,
    ) { return terminal(WorthQueryApplicationCommitOutcome::Denied(denial)); }
    let ordinary_basis = conditional_definition.is_none()
        && aftermath_causality.is_none()
        && elevation_currentness.is_none();
    if let Err(outcome) = validate_elevation_currentness(admission.admitted_at(), elevation_currentness) {
        return terminal(outcome);
    }
    if let Err(outcome) = validate_workflow_deadline(workflow_deadline) {
        return terminal(outcome);
    }
    let (lease, effect_routes, content_attachments) = match expand_signing_and_readmit_basis(
        execution,
        phase,
        application,
        &mut admission,
        read_set.lease,
        current_product,
        ordinary_basis,
        signed_creation,
        &mut effects,
        read_set.facts,
        read_set.effect_routes,
        content_attachments,
        &idempotency,
        aftermath_causality.as_ref(),
    ) {
        Ok(parts) => parts,
        Err(outcome) => return terminal(outcome),
    };
    prepare_authorized_application_commit(
        application,
        WorthQueryCurrentApplicationCommit {
            coupled_outputs,
            admission,
            lease,
            provider: WorthQueryProviderAttemptPreparation {
                savepoint_transaction,
                inbound_completion,
                workflow_origin: None,
                local_action_settlement: read_set.local_action_settlement,
                body_external_emission,
                required_output_demand,
                installed_read_scopes: read_set.installed_read_scopes,
                effect_routes,
                application_projection: read_set.application_projection,
                original_read: read_set.original_read,
                consumed_outputs: read_set.consumed_outputs,
                application_effect_count: effects.len(),
                effects,
                content_attachments,
                preimage_demand,
                conditional_definition,
                effect_posture,
                output_correspondence,
                persistent_names,
                retain_output_demand_observation,
                retain_client_observation,
                producer_required_invariants,
                output_currentness_facts,
                workflow_settlement,
            },
            idempotency,
            aftermath_causality,
            workflow_approval_authority,
        },
    )
}

#[inline(never)]
#[allow(clippy::too_many_arguments)]
fn expand_signing_and_readmit_basis<Schema, Operation, Input, Scope>(
    execution: &worth_execution::ExecutionRequest<'_, '_>,
    phase: &WorthQueryAdvancementPhase<'_>,
    application: &WorthQueryPrimaryGraphApplicationRuntime<Schema>,
    admission: &mut WorthQueryAdmittedApplicationOperation<Schema, Operation, Input, Scope>,
    lease: WorthQueryApplicationSnapshotLease,
    current_product: crate::basis::WorthQueryProductBranchLease,
    ordinary_basis: bool,
    signed_creation: Option<
        crate::domain_computation::primary_graph::application_attempt::signed_creation::SignedCreationState<Schema>,
    >,
    effects: &mut Vec<WorthQueryApplicationRealizedEffect>,
    facts: crate::domain_computation::primary_graph::application_checkpoint::facts::FactPayload,
    effect_routes: crate::domain_computation::primary_graph::application_attempt::dependency_identity::content_tree::CompletedFactRoutes,
    content_attachments: worth_relational::facade::content::RelationalContentAttachments,
    idempotency: &WorthQueryApplicationIdempotencyBinding,
    aftermath_causality: Option<&WorthQueryPendingAftermathCausality>,
) -> Result<
    (
        WorthQueryApplicationSnapshotLease,
        crate::domain_computation::primary_graph::application_attempt::dependency_identity::content_tree::CompletedFactRoutes,
        worth_relational::facade::content::RelationalContentAttachments,
    ),
    WorthQueryApplicationCommitOutcome,
>
where
    Schema: ApplicationSchema,
{
    crate::domain_computation::primary_graph::application_attempt::signing_lifecycle::validate_incoming(
        &lease,
        effects,
        signed_creation.as_ref(),
        execution,
        admission.scope_entity_id(),
    )?;
    crate::domain_computation::primary_graph::application_attempt::signed_creation::publish(
        signed_creation,
        effects,
        phase
            .execution_for(&application.runtime.product_runtime)
            .expect("phase readmitted for this runtime"),
        &lease,
        idempotency,
    )?;
    let lifecycle =
        crate::domain_computation::primary_graph::application_attempt::signing_lifecycle::expand(
            admission,
            &lease,
            effects,
            facts,
            phase
                .execution_for(&application.runtime.product_runtime)
                .expect("phase readmitted for this runtime"),
            *idempotency.key_identity(),
        )?;
    let effect_routes = if effect_routes.matches_body(&lifecycle.facts) {
        effect_routes
    } else {
        crate::domain_computation::primary_graph::application_attempt::CompletedFactRoutes::from_facts(
            lifecycle.facts.clone(),
            crate::domain_computation::primary_graph::StorageControl::new(
                execution.allocation_policy(),
                Some(admission.publication_request()),
            ),
        )
        .map_err(|cause| {
            WorthQueryApplicationCommitOutcome::Denied(
                WorthQueryApplicationCommitDenial::signing_lifecycle_attempt(
                    cause.into_attempt_denial(admission.operation()),
                ),
            )
        })?
    };
    let content_attachments = super::super::domain_value_write::admit(
        execution,
        application.installed_schema.value_bindings(),
        &lease.layout,
        effects,
        lease.product().relational_basis(),
        &content_attachments,
        aftermath_causality
            .map(|causality| causality.prepared_correction().content()),
    )
    .map_err(WorthQueryApplicationCommitOutcome::Denied)?;
    let lease = readmit_current_basis(
        execution,
        application,
        admission,
        lease,
        current_product,
        ordinary_basis,
    )?;
    Ok((lease, effect_routes, content_attachments))
}
