//! Preserve the effect-lowering refusal when binding an application proposal.
use super::WorthQueryProviderAttemptPreparation;
use crate::domain_computation::primary_graph::application_attempt::provider_binding::{
    prepare_provider_attempt, WorthQueryPreparedApplicationProviderAttempt,
};
use worth_query_execution_runtime::facade::WorthQueryApplicationAttemptDenial;

pub(super) fn prepare_application_provider_attempt(
    provider: &crate::domain_computation::primary_graph::provider::WorthQueryPrimaryGraphProvider,
    lease: &super::WorthQueryApplicationSnapshotLease,
    preparation: WorthQueryProviderAttemptPreparation,
    mutation_partition: worth_relational::facade::identity::PartitionId,
) -> Result<WorthQueryPreparedApplicationProviderAttempt, WorthQueryApplicationAttemptDenial> {
    prepare_provider_attempt(
        Some(provider),
        &|entity, aspect| lease.layout.aspect_binding(entity, aspect),
        mutation_partition,
        preparation.application_effect_count,
        preparation.installed_read_scopes,
        preparation.effect_routes,
        preparation.application_projection,
        preparation.original_read,
        preparation.consumed_outputs,
        preparation.effects,
        preparation.preimage_demand,
        preparation.conditional_definition,
        preparation.output_correspondence,
        preparation.retain_output_demand_observation,
        preparation.retain_client_observation,
        preparation.producer_required_invariants,
        preparation.output_currentness_facts,
    )
    .and_then(|prepared| prepared.with_persistent_names(preparation.persistent_names))
    .and_then(|prepared| {
        prepared.with_inbound_completion(provider, preparation.inbound_completion.as_deref())
    })
    .map(|prepared| {
        prepared
            .with_savepoint_transaction(preparation.savepoint_transaction)
            .with_blob_promotion(preparation.blob_promotion)
            .with_content_attachments(preparation.content_attachments)
            .with_workflow_origin(preparation.workflow_origin)
            .with_local_action_settlement(preparation.local_action_settlement)
            .with_body_external_emission(preparation.body_external_emission)
            .with_required_output_demand(preparation.required_output_demand)
    })
}
