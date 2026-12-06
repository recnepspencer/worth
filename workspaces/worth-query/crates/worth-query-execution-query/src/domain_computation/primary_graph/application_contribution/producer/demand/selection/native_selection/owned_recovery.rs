//! Activate only the recovered descriptor selected by Native at the request basis.
use super::*;
use worth_query_execution_lineage::facade::ports::ApplicationOutputLineageInternalPort as _;
use worth_runtime_world::facade::ProductBranchObservation;

use crate::domain_computation::primary_graph::{
    application_checkpoint::decode_checkpoint_computation,
    application_query::WorthQueryCheckpointSourceIdentity,
    output_lineage::{
        owned_selection::OutputPublicationSelection, RecordedSourceIdentity,
        WorthQueryApplicationOutputLineage,
    },
};
use crate::equality_type_id::EqualityTypeId as TypeId;
use worth_query_execution_contracts::facade::WorthQueryOperationScopeEntityBinding;
use worth_relational::facade::mvcc::CompanionPreflightStop as Stop;

impl<Schema: ApplicationSchema + 'static> WorthQueryPrimaryGraphApplicationRuntime<Schema> {
    pub(in super::super) fn readmit_owned_output_candidate(
        &self,
        execution: &worth_execution::ExecutionRequest<'_, '_>,
        observation: &ProductBranchObservation,
        scope: WorthQueryOperationScopeEntityBinding,
        partition: [u8; 32],
        output_bindings: &[TypeId],
        publication: &OutputPublicationSelection<'_>,
        lineage: &mut WorthQueryApplicationOutputLineage,
    ) -> Result<bool, Stop> {
        let Some(epoch) = publication.owned_source_epoch() else {
            return Ok(false);
        };
        for recovered in self
            .outputs
            .recovered_outputs
            .matching_source_epoch(scope, partition, epoch)
        {
            execution
                .consult()
                .map_err(|cause| Stop::Execution(cause.into()))?;
            let Some(binding) = recovered.correspondence.binding_type() else {
                continue;
            };
            let checkpoint = &recovered.checkpoint;
            if !output_bindings.contains(&binding)
                || !publication.admits_checkpoint(execution, checkpoint)?
            {
                continue;
            }
            let source = RecordedSourceIdentity::Checkpoint(
                WorthQueryCheckpointSourceIdentity::new(checkpoint.source),
            );
            if let Some(bytes) = checkpoint.producer_facts.as_deref() {
                let (facts, computation) = decode_checkpoint_computation(
                    bytes,
                    checkpoint.producer_fact_wire_version,
                    None,
                    execution.allocation_policy(),
                )
                .map_err(|_| Stop::SelectedSourceMismatch)?
                .into_parts();
                return Ok(lineage
                    .record_restoration(
                        binding,
                        self.authority_identity().as_u64(),
                        self.installed_schema.binding_identity(),
                        scope,
                        observation,
                        std::sync::Arc::clone(&recovered.correspondence),
                        source,
                        partition,
                        checkpoint.producer_dependency,
                        checkpoint.idempotency_key,
                        computation.retain_facts(facts),
                        None,
                        Some(checkpoint.clone()),
                        None,
                    )
                    .is_some());
            }
            lineage.record_prior_output(
                binding, self.authority_identity().as_u64(), self.installed_schema.binding_identity(),
                scope, observation.lifecycle_incarnation(), observation.reference_generation().get(),
                std::sync::Arc::clone(&recovered.correspondence),
                crate::domain_computation::primary_graph::output_lineage::PriorOutputOrigin::Recovered {
                    source_identity: source, checkpoint: Some(checkpoint.clone()),
                },
                partition, checkpoint.producer_dependency, checkpoint.idempotency_key,
            );
            return Ok(true);
        }
        Ok(false)
    }
}
