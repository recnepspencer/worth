//! Rejoin actual World originals with their owning Query operation family.
use super::*;
use worth_query_execution_attempt::facade::ports::PrimaryGraphProviderInternalPort as _;
use worth_query_execution_lineage::facade::ports::PrimaryGraphIntegrationHandleInternalPort as _;
use worth_query_execution_query::facade::ports::ApplicationRuntimeCoreInternalPort as _;
use worth_query_execution_runtime::facade::ports::ProductRuntimeInternalPort as _;
impl<Schema: worth_query_installation::facade::ApplicationSchema + 'static, Program: 'static>
    ReadmittedHomeQueryService<Schema, Program>
{
    pub(super) fn admit_original_custody(
        &self,
        execution: &worth_execution::ExecutionRequest<'_, '_>,
    ) -> Result<(), QueryHomeCustodyReadmissionDenial> {
        use QueryHomeCustodyReadmissionDenial as Denial;
        let application = self.runtime.runtime();
        let owner = &application.inner.runtime.product_runtime_ref().owner_ref();
        let snapshot = owner
            .inspection_port()
            .recovery_snapshot()
            .map_err(|cause| Denial::World(RuntimeWorldServiceDenial::OwnerUnavailable(cause)))?;
        if snapshot.reserved() != 0 || snapshot.abandoned() != 0 || snapshot.updating() != 0 {
            return Err(Denial::UnclassifiedWorldCustody);
        }
        let recovery = owner.recovery_port();
        let mut after = None;
        loop {
            execution.consult().map_err(Denial::Execution)?;
            let page = owner
                .inspection_port()
                .recovery_page(
                    after.as_ref(),
                    std::num::NonZeroUsize::new(32).expect("nonzero page"),
                )
                .map_err(Denial::World)?;
            for row in page.rows() {
                match row.state() {
                    RuntimeWorldRecoveryRecordState::Recovered => {}
                    RuntimeWorldRecoveryRecordState::Active
                    | RuntimeWorldRecoveryRecordState::Abandoned
                    | RuntimeWorldRecoveryRecordState::Retained
                    | RuntimeWorldRecoveryRecordState::Busy => {
                        return Err(Denial::UnclassifiedWorldCustody)
                    }
                }
                match row.recovered_original() {
                    Some(RuntimeWorldRecoveredOriginal::Publication) => {}
                    // Attachment decides every recovered creation first; one
                    // here has no Query key or operation family to rejoin.
                    Some(RuntimeWorldRecoveredOriginal::BranchCreation) => {
                        return Err(Denial::UndecidedBranchCreation)
                    }
                    None => return Err(Denial::UnclassifiedWorldCustody),
                }
                let effects = recovery
                    .inspect_recovered_effects(row.handle())
                    .map_err(Denial::Recovery)?;
                if let Some(support) = application.installed_program_support()
                    && support
                        .lifecycle()
                        .is_adoption_original(&effects)
                        .map_err(|_| Denial::UnclassifiedWorldCustody)?
                {
                    let native_present = effects.native_receipt().is_some();
                    support
                        .lifecycle()
                        .record_cold_adoption_original(native_present);
                    if !native_present {
                        let actual = effects.attempt_identity();
                        let attempt=worth_foundational::facade::DurableCompositePublicationAttemptIdentity::from_recorded(actual.owner_identity().durable().expect("Home original"),actual.ordinal());
                        self.release_empty_original(execution, effects)?;
                        support
                            .lifecycle()
                            .release_branch_adoption(execution, attempt)
                            .map_err(|_| Denial::UnclassifiedWorldCustody)?;
                    }
                    // Native-bearing adoption remains in the real catalogue.
                    continue;
                }
                if effects.native_receipt().is_none() {
                    self.release_empty_original(execution, effects)?;
                    continue;
                }
                if let Some(native) = effects.native_effect()
                    && is_generated_materialization_original(
                        execution,
                        application
                            .inner
                            .runtime
                            .primary_provider_ref()
                            .graph_ref(),
                        native.subject().position(),
                        native.semantic_result(),
                    )?
                {
                    // Native-bearing generated materialization suspension or
                    // restoration carries no application idempotency key and
                    // remains in World's real recovery catalogue.
                    continue;
                }
                if let Some((entity, completion)) = application
                    .inner
                    .runtime
                    .primary_provider_ref()
                    .recovered_inbound_completion_row(execution, &effects)
                    .map_err(|_| Denial::OriginalBindingUnavailable)?
                {
                    application
                        .inner
                        .admit_recovered_inbound_completion(execution, &effects, entity, completion)
                        .map_err(Denial::InboundCustody)?;
                    continue;
                }
                application
                    .inner
                    .runtime
                    .primary_provider_ref()
                    .admit_recovered_idempotency(execution, row.handle().clone(), &effects)
                    .map_err(original_binding_denial)?;
            }
            after = page.next_after().cloned();
            if after.is_none() {
                break;
            }
        }
        let mut after = None;
        loop {
            let page = recovery
                .released_original_page(
                    execution,
                    after.as_ref(),
                    std::num::NonZeroUsize::new(32).expect("nonzero page"),
                )
                .map_err(Denial::ReleasedSource)?;
            for original in page.rows() {
                if let Some(support) = application.installed_program_support()
                    && support
                        .lifecycle()
                        .is_released_adoption_original(original)
                        .map_err(|_| Denial::UnclassifiedWorldCustody)?
                {
                    continue;
                }
                if original.native_receipt().is_none() {
                    continue;
                }
                if let (Some(position), Some(semantic)) =
                    (original.native_position(), original.native_semantic_result())
                    && is_generated_materialization_original(
                        execution,
                        application
                            .inner
                            .runtime
                            .primary_provider_ref()
                            .graph_ref(),
                        position,
                        semantic,
                    )?
                {
                    // Released generated materialization original has no
                    // application idempotency key.
                    continue;
                }
                if application
                    .inner
                    .runtime
                    .primary_provider_ref()
                    .released_inbound_completion_row(execution, original)
                    .map_err(|_| Denial::OriginalBindingUnavailable)?
                    .is_some()
                {
                    // A released internal completion is not an application key
                    // and is not canonical World completion. Accepted custody
                    // remains retryable against its actual original outbox.
                    continue;
                }
                application
                    .inner
                    .runtime
                    .primary_provider_ref()
                    .admit_released_idempotency(execution, original)
                    .map_err(original_binding_denial)?;
            }
            after = page.next_after().cloned();
            if after.is_none() {
                return Ok(());
            }
        }
    }
}

fn is_generated_materialization_original(
    execution: &worth_execution::ExecutionRequest<'_, '_>,
    graph: &worth_query_execution_lineage::facade::primary_graph::WorthQueryPrimaryGraphIntegrationHandle,
    position: worth_relational::facade::publication::PatchStreamPosition,
    semantic: &worth_relational::facade::transactions::RelationalCommitSemanticResult,
) -> Result<bool, QueryHomeCustodyReadmissionDenial> {
    if !semantic.created_entities().is_empty() || !semantic.created_relations().is_empty() {
        return Ok(false);
    }
    let after_position = position
        .0
        .checked_sub(1)
        .filter(|value| *value > 0)
        .map(worth_relational::facade::publication::PatchStreamPosition);
    let batch = graph
        .with_runtime(execution, |native| {
            native.publication().patch_stream().read(
                execution,
                worth_relational::facade::publication::PatchStreamRequest {
                    after_position,
                    max_commits: 1,
                },
            )
        })
        .map_err(|_| QueryHomeCustodyReadmissionDenial::OriginalBindingUnavailable)?;
    let Some(envelope) = batch.patches.first() else {
        return Ok(false);
    };
    if envelope.position != position || envelope.authoritative_record_patches.is_empty() {
        return Ok(false);
    }
    Ok(envelope.authoritative_record_patches.iter().all(|patch| {
        matches!(
            patch.structural_change,
            worth_relational::facade::publication::RecordStructuralChange::MaterializationSuspended
                | worth_relational::facade::publication::RecordStructuralChange::Rematerialized
        )
    }))
}

pub(super) fn original_binding_denial(
    cause: crate::domain_computation::primary_graph::provider::WorthQueryProviderIdempotencyResolutionDenial,
) -> QueryHomeCustodyReadmissionDenial {
    use crate::domain_computation::primary_graph::provider::WorthQueryProviderIdempotencyResolutionDenial as Source;
    use QueryHomeCustodyReadmissionDenial as Denial;
    match cause {
        Source::ForeignAffinity => Denial::ForeignOriginalAffinity,
        Source::RetentionCapacityExhausted | Source::RetentionIdentityExhausted => {
            Denial::OriginalMemoryAdmission
        }
        Source::PreparationBusy
        | Source::ActiveSnapshotCapacityExhausted { .. }
        | Source::SnapshotIdentityExhausted
        | Source::RecordedIntentUnverifiable
        | Source::ExecutionDenied(_)
        | Source::Unavailable
        | Source::NativeKeyLookup { .. } => Denial::OriginalBindingUnavailable,
    }
}
