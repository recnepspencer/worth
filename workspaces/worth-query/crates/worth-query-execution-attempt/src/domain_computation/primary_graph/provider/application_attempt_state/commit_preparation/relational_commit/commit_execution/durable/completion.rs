//! Consume the actual terminal custody only after owner progression has returned.
use super::*;
use worth_query_execution_lineage::facade::ports::ProductUnpublishedApplicationInternalPort as _;
use worth_query_execution_runtime::facade::ports::ProductPublicationBindingInternalPort as _;
#[inline(never)]
pub(super) fn finish(
    provider: &WorthQueryPrimaryGraphProvider,
    mut guard: QueryDurablePreparationGuard,
    outcome: Result<progression::Progress, worth_execution::WorkCeilingDenial>,
) -> Result<WorthQueryCommittedApplicationSession, Stop> {
    // Actual terminal custody wins over a late framework stop. No performed
    // result or deleted-record refusal is reconstructed from a progress marker.
    if matches!(guard.preparation_mut().world, World::OpenRefused(_)) {
        return Err(finish_open_refused(guard));
    }
    if matches!(guard.preparation_mut().world, World::NoEffect(_)) {
        return Err(finish_no_effect(guard));
    }
    if matches!(guard.preparation_mut().world, World::Performed(_)) {
        return Ok(finish_performed(guard));
    }
    if matches!(guard.preparation_mut().world, World::Unpublished(_)) {
        return Err(finish_unpublished(provider, guard));
    }
    match outcome {
        Ok(progression::Progress::Pending(stage)) => Err(pending(guard, provider, stage)),
        Ok(progression::Progress::Terminal) => {
            unreachable!("terminal retains its actual raw owner")
        }
        Err(cause) => {
            let retained = guard.preparation_mut();
            let stage = retained.stage();
            retained.query_denial.get_or_insert(Cause::Request(cause));
            Err(pending(guard, provider, stage))
        }
    }
}

#[inline(never)]
fn finish_open_refused(guard: QueryDurablePreparationGuard) -> Stop {
    let (mut retained, reservation) = guard.finish();
    let World::OpenRefused(cause) = std::mem::replace(&mut retained.world, World::RecoveryOnly)
    else {
        unreachable!()
    };
    retained
        .query
        .attempt
        .release_successor_observation_reservations();
    reservation.release();
    refused_before_open(retained.query, cause)
}

#[inline(never)]
fn finish_no_effect(guard: QueryDurablePreparationGuard) -> Stop {
    let (retained, reservation) = guard.finish();
    let World::NoEffect(no_effect) = retained.world else {
        unreachable!()
    };
    drop(retained.query);
    reservation.release();
    world_stop::world_no_effect(no_effect)
}

#[inline(never)]
fn finish_performed(guard: QueryDurablePreparationGuard) -> WorthQueryCommittedApplicationSession {
    let (mut retained, reservation) = guard.finish();
    let World::Performed(performed) = std::mem::replace(&mut retained.world, World::RecoveryOnly)
    else {
        unreachable!()
    };
    let generation = retained.authored_completion.as_ref().map(|completion| {
        let output = performed
            .component_results()
            .signal()
            .durable_advance_output()
            .expect("the authored intent performed with its original Signal output");
        completion
            .installed_lowering(output)
            .expect("World admitted the original projection before movement")
            .signal_definition_generation()
    });
    let committed = into_managed(retained).complete_live(performed, generation);
    reservation.release();
    committed
}

#[inline(never)]
fn finish_unpublished(
    provider: &WorthQueryPrimaryGraphProvider,
    mut guard: QueryDurablePreparationGuard,
) -> Stop {
    let product = guard
        .preparation_mut()
        .query
        .attempt
        .affinity()
        .product_publication()
        .clone();
    let (mut retained, reservation) = guard.finish();
    let World::Unpublished(effects) = std::mem::replace(&mut retained.world, World::RecoveryOnly)
    else {
        unreachable!()
    };
    let handle = effects.recovery_handle();
    reservation.retain_managed(handle, into_managed(retained));
    Stop::ProductUnpublished(
        worth_query_execution_runtime::facade::ports::OpaqueProductPublicationOutcome::new(
            crate::domain_computation::WorthQueryProductUnpublishedApplication::from_effects(
                effects,
                product.recovery(),
                provider.unpublished_idempotency_disposition(),
            ),
            true,
        ),
    )
}

#[inline(never)]
fn pending(
    mut guard: QueryDurablePreparationGuard,
    provider: &WorthQueryPrimaryGraphProvider,
    stage: Stage,
) -> Stop {
    let retained = guard.preparation_mut();
    retained.stage = stage;
    let native_error = match &retained.query_denial {
        Some(Cause::Candidate(super::durable_custody::QueryCandidatePreparationDenial::Native(
            error,
        ))) => Some(error.clone()),
        _ => None,
    };
    let mut pending = Pending::new(
        stage,
        retained.recovery_handle.clone(),
        retained
            .query
            .attempt
            .affinity()
            .product_publication()
            .recovery(),
        provider.unpublished_idempotency_disposition(),
    );
    if let Some(error) = native_error {
        pending = pending.with_native_preparation_error(error);
    }
    Stop::ProductPreparationPending(
        worth_query_execution_runtime::facade::ports::OpaqueProductPublicationOutcome::new(
            pending.retaining_preparation(Box::new(guard)),
            true,
        ),
    )
}

#[inline(never)]
fn into_managed(retained: RetainedQueryDurablePreparation) -> ManagedUnpublishedAttempt {
    let query = retained.query;
    ManagedUnpublishedAttempt {
        _completion: query.completion,
        publication_mode: if query
            .attempt
            .idempotency()
            .conditional_definition_identity()
            .is_some()
        {
            managed_unpublished::ManagedUnpublishedPublicationMode::ConditionalDefinition
        } else {
            managed_unpublished::ManagedUnpublishedPublicationMode::Ordinary
        },
        attempt: query.attempt,
        members: query.members,
        prepared_group_publications: query.prepared_group_publications,
        group_evidence: query.group_evidence,
        group_emissions: query.group_emissions,
        predicate: query.predicate,
        work: query.work,
        index_maintenance_work: query
            .index_maintenance_work
            .expect("same candidate indexes prepared"),
        retained_preimage: query.retained_preimage,
        preimage_retention_work: query.preimage_retention_work,
        before: query.before,
        managed_views: query.managed_views,
        source_fact_rebase: query.source_fact_rebase,
        required_prerequisites: query.required_prerequisites,
        prepared_lineage_slot: retained.prepared_lineage_slot,
        prepared_output_witness: query.prepared_output_witness,
        prepared_touched_records: query
            .prepared_touched_records
            .expect("same candidate touched records prepared"),
        lineage_metadata: None,
        reserved_terminal: retained.terminal,
    }
}
