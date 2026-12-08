use worth_query_execution_runtime::facade::request_execution::phase_custody::{
    execution_for, settle_admitted_at,
};
mod candidate_validation;
use super::*;
use candidate_validation::{validate_candidate, validate_fresh_candidate};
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
        expected_head,
        elevation_currentness,
        aftermath_causality,
    } = request;
    use worth_query_execution_attempt::facade::ports::{
        CompleteReadSetInternalPort as _, CompleteReadSetParts, EffectProgramInternalPort as _,
        EffectProgramParts,
    };
    let (core, _) = entry.program.read_set().admission().reentry_parts();
    if let Err(outcome) = crate::domain_computation::primary_graph::application_attempt::effect_program::installed_reentry::validate_commit_lapse_in_advancement(&entry.application.product_runtime, entry.phase, core)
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
        blob_stagings,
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
        let stages = authored_stages.into_iter().map(|stage| {
            stage
                .downcast::<crate::domain_computation::primary_graph::application_contribution::authored_edit::CapturedAuthoredEditStage<Schema>>()
                .map(|stage| *stage)
        }).collect::<Result<Vec<_>, _>>();
        let Ok(stages) = stages else {
            return terminal(denied_with_detail(
                DenialStage::DecisionReadSet,
                "authored stage does not match the program schema",
            ));
        };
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
    if let Err(outcome) = validate_candidate(
        admission.reentry_parts().0,
        read_set.local_action_settlement.as_ref(),
        mutation_proof.as_ref(),
        workflow_settlement.is_some(),
        &idempotency,
        effect_posture,
        &read_set.effect_routes,
        &read_set.facts,
    ) {
        return terminal(outcome);
    }
    let retained_product = read_set.lease.product();
    let selected = if expected_head.is_some() {
        // Lookup uses the retained occurrence, and resolves against its live
        // key index under the caller's branch commit coordination.
        retained_product.retained_clone()
    } else {
        match select_current_product(
            &application.product_runtime,
            &application.outputs.output_demands,
            retained_product,
        ) {
            Ok(product) => product,
            Err(outcome) => return terminal(outcome),
        }
    };
    if idempotency.authored_stage_identity().is_none()
        && let Some(outcome) = resolve_retained_idempotency(
            execution,
            application,
            &mut admission,
            &selected,
            idempotency,
            aftermath_causality.as_ref(),
            coordination,
        )
    {
        return terminal(outcome);
    }
    let current_product = match expected_head {
        Some(expected) => {
            // Resolving a key can finish pending publication. Compare only
            // after resolution, with the same branch writer still held.
            match select_current_product(
                &application.product_runtime,
                &application.outputs.output_demands,
                retained_product,
            ) {
                Ok(current)
                    if matches_head(expected, retained_product)
                        && matches_head(expected, &current) =>
                {
                    current
                }
                Ok(_) => {
                    return terminal(WorthQueryApplicationCommitOutcome::Denied(
                        WorthQueryApplicationCommitDenial::expected_head_moved(),
                    ))
                }
                Err(outcome) => return terminal(outcome),
            }
        }
        None => selected,
    };
    let conditional_definition = match validate_fresh_candidate(
        admission.reentry_parts().0,
        conditional_definition,
        new_commit_refusal,
        read_set.workflow_birth_binding.as_ref(),
        read_set.workflow_succession_binding.as_ref(),
        mutation_proof.as_ref(),
        &idempotency,
    ) {
        Ok(definition) => definition,
        Err(outcome) => return terminal(outcome),
    };
    let ordinary_basis = expected_head.is_none()
        && conditional_definition.is_none()
        && aftermath_causality.is_none()
        && elevation_currentness.is_none();
    if let Some(currentness) = elevation_currentness {
        let commit_at = settle_admitted_at(phase, || {
            application.authorization_clock.admission_timestamp()
        });
        if let Err(outcome) = validate_elevation_currentness(commit_at, currentness) {
            return terminal(outcome);
        }
    }
    if let Err(outcome) = validate_workflow_deadline(workflow_deadline) {
        return terminal(outcome);
    }
    let (lease, effect_routes, content_attachments, blob_promotion) =
        match expand_signing_and_readmit_basis(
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
            blob_stagings,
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
                blob_promotion,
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

fn matches_head(
    expected: &worth_query_execution_contracts::facade::WorthQueryExpectedHead,
    head: &crate::basis::WorthQueryProductBranchLease,
) -> bool {
    expected.matches(
        head.lifecycle_incarnation(),
        head.selected_commit(),
        head.reference_generation().get(),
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
    blob_stagings: std::collections::BTreeMap<[u8; 32], worth_runtime_world::facade::StagedBlobId>,
    idempotency: &WorthQueryApplicationIdempotencyBinding,
    aftermath_causality: Option<&WorthQueryPendingAftermathCausality>,
) -> Result<
    (
        WorthQueryApplicationSnapshotLease,
        crate::domain_computation::primary_graph::application_attempt::dependency_identity::content_tree::CompletedFactRoutes,
        worth_relational::facade::content::RelationalContentAttachments,
        Option<worth_runtime_world::facade::BlobPromotion>,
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
    let advancement = execution_for(phase, &application.product_runtime).map_err(|_| {
        denied_with_detail(DenialStage::DecisionReadSet, "foreign commit advancement")
    })?;
    crate::domain_computation::primary_graph::application_attempt::signed_creation::publish(
        signed_creation,
        effects,
        advancement,
        &lease,
        idempotency,
    )?;
    let lifecycle =
        crate::domain_computation::primary_graph::application_attempt::signing_lifecycle::expand(
            admission,
            &lease,
            effects,
            facts,
            advancement,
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
    let principal = admission.reentry_parts().0.blob_principal();
    let mut blobs = super::super::domain_value_write::BlobWriteAdmission::new(
        blob_stagings,
        principal,
        application
            .global_principals
            .get()
            .and_then(|source| source.world.upgrade()),
        admission
            .publication_request()
            .clock()
            .sampler()
            .monotonic(),
    );
    let content_attachments = super::super::domain_value_write::admit(
        execution,
        application.installed_schema.value_bindings(),
        &lease.layout,
        effects,
        &mut blobs,
        lease.product().relational_basis(),
        &content_attachments,
        aftermath_causality.map(|causality| causality.prepared_correction().content()),
    )
    .map_err(WorthQueryApplicationCommitOutcome::Denied)?;
    let blob_promotion = blobs
        .claim()
        .map_err(WorthQueryApplicationCommitOutcome::Denied)?;
    let lease = readmit_current_basis(
        execution,
        application.program_support.as_ref(),
        admission,
        lease,
        current_product,
        ordinary_basis,
    )?;
    Ok((lease, effect_routes, content_attachments, blob_promotion))
}
