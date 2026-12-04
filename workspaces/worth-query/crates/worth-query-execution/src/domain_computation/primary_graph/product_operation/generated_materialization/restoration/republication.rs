//! The lineage and mark rows of a restored generated output.

use std::sync::Arc;
use worth_query_execution_attempt::facade::ports::PrimaryGraphProviderInternalPort as _;
use worth_query_execution_lineage::facade::ports::ApplicationOutputLineageInternalPort as _;
use worth_query_execution_lineage::facade::ports::PrimaryGraphIntegrationHandleInternalPort as _;
use worth_query_execution_query::facade::ports::ApplicationRuntimeCoreInternalPort as _;

use worth_query_installation::facade::ApplicationSchema;
use worth_runtime_world::facade::ProductBranchObservation;

use super::super::ProducerQualification;
use crate::domain_computation::primary_graph::output_lineage::invalidation::register_republished;
use crate::domain_computation::primary_graph::output_lineage::PreparedNativeOutputWitness;
use crate::domain_computation::primary_graph::{
    WorthQueryApplicationOutputCorrespondence, WorthQueryPrimaryGraphApplicationRuntime,
};
use worth_query_execution_contracts::facade::FullVerificationReason;

impl<Schema: ApplicationSchema> WorthQueryPrimaryGraphApplicationRuntime<Schema> {
    /// A restoration republishes the exact retained output on the runtime
    /// that performed it. Its row therefore continues the suspended performed
    /// record: the same consumed outputs, completed read and prepared input,
    /// and a witness sealed over the re-created entities at the restoration
    /// commit. The row's first reader compares it in full, so a demand reuses
    /// the restored output instead of performing it a second time.
    ///
    /// A suspended record that retained no performed proof has nothing to
    /// continue. It is recorded as a restored row, Fresh until verified.
    pub(super) fn record_restored_generated_output(
        &self,
        execution: &worth_execution::ExecutionRequest<'_, '_>,
        observation: &ProductBranchObservation,
        correspondence: Arc<WorthQueryApplicationOutputCorrespondence>,
        producer: ProducerQualification,
    ) {
        let graph = &self.inner.runtime.primary_provider_ref().graph_ref();
        let owner = &graph.source_owner_ref().invalidation_owner;

        let sealed = graph.with_runtime(execution, |runtime| {
            let prepared = PreparedNativeOutputWitness::prepare_republication(
                &correspondence,
                &graph.layout_ref(),
            )
            .ok()??;
            let committed = runtime
                .snapshots()
                .snapshot_for_observation(&observation.basis().relational_basis().observation())
                .ok()?;
            let witness = prepared.finish(&correspondence, runtime, &committed);
            let read_basis = runtime.read_truth().positioned_snapshot(&committed).ok();
            crate::relational_snapshot_release::release_query_snapshot(runtime, &committed);
            witness.zip(read_basis)
        });
        let mut lineage = graph
            .output_lineage_ref()
            .lock()
            .expect("application output lineage lock is available");
        let republished = sealed.and_then(|(witness, read_basis)| {
            let republished = lineage.prepare_republication(
                producer.output_binding_type,
                producer.runtime_authority,
                &producer.schema,
                producer.scope,
                producer.output_occurrence,
                producer.output_generation,
                producer.source_partition_identity,
                &correspondence,
                &producer.observed_source_facts,
                witness,
                crate::domain_computation::primary_graph::application_attempt::retained_decision_facts::StorageControl::new(execution.allocation_policy(), None),
            )?;
            Some((republished, read_basis))
        });
        let branch = observation
            .basis()
            .relational_basis()
            .identity()
            .branch_id();
        let Some((republished, read_basis)) = republished else {
            let restored = lineage.record_restoration(
                producer.output_binding_type,
                producer.runtime_authority,
                producer.schema,
                producer.scope,
                observation,
                correspondence,
                producer.recorded_source_identity,
                producer.source_partition_identity,
                producer.producer_dependency_identity,
                producer.idempotency_key_identity,
                producer.observed_source_facts,
                None,
                None,
                producer.producing_implementation,
            );
            drop(lineage);
            if let Some(record) = restored {
                owner.retain_output_selection_visibility(branch, &record.identity);
            }
            return;
        };
        let Some(record) = lineage.record_republished_restoration(
            producer.output_binding_type,
            producer.runtime_authority,
            producer.schema,
            producer.scope,
            observation,
            correspondence,
            producer.recorded_source_identity,
            producer.source_partition_identity,
            producer.producer_dependency_identity,
            producer.idempotency_key_identity,
            producer.observed_source_facts,
            republished,
        ) else {
            return;
        };
        drop(lineage);
        let Some(witness) = record.witness.get() else {
            owner.retain_output_selection_visibility(branch, &record.identity);
            // A row that holds no sealed witness has nothing to register:
            // its first reader verifies it in full.
            graph
                .output_lineage_ref()
                .lock()
                .expect("application output lineage lock is available")
                .require_settlement_verification(
                    &record.identity,
                    FullVerificationReason::NativeRevisionUnavailable,
                );
            return;
        };
        // The World effect is already authoritative. A row that could not be
        // registered keeps its typed full-verification requirement.
        if let Err(reason) = register_republished(
            owner,
            &record.predecessor,
            Arc::clone(&record.identity),
            record.facts,
            &record.consumed_outputs,
            witness,
            read_basis,
        ) {
            owner.retain_output_selection_visibility(branch, &record.identity);
            graph
                .output_lineage_ref()
                .lock()
                .expect("application output lineage lock is available")
                .require_settlement_verification(&record.identity, reason);
        }
    }
}

mod court_doors_for_test;
