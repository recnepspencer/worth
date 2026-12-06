//! One insertion owner for checkpoint priors and Native-restored producer antecedents.
use super::*;
impl WorthQueryApplicationOutputLineage {
    #[allow(clippy::too_many_arguments)]
    pub fn record_prior_output(
        &mut self,
        output_binding: TypeId,
        runtime_authority: u64,
        schema: ApplicationSchemaBindingIdentity,
        scope: worth_query_execution_contracts::facade::WorthQueryOperationScopeEntityBinding,
        occurrence: worth_runtime_world::facade::ProductBranchIncarnation,
        generation: u64,
        correspondence: Arc<WorthQueryApplicationOutputCorrespondence>,
        origin: PriorOutputOrigin,
        source_partition_identity: [u8; 32],
        producer_dependency_identity: Option<[u8; 32]>,
        idempotency_key_identity: [u8; 32],
    ) -> bool {
        let native_selected = matches!(&origin, PriorOutputOrigin::SelectedCheckpoint { .. });
        let (source_identity, checkpoint, required_publication, producing_implementation) =
            match origin {
                PriorOutputOrigin::Recovered {
                    source_identity,
                    checkpoint,
                } => {
                    let implementation = checkpoint
                        .as_ref()
                        .map(|checkpoint| checkpoint.implementation);
                    (Some(source_identity), checkpoint, None, implementation)
                }
                PriorOutputOrigin::SelectedCheckpoint {
                    source_identity,
                    checkpoint,
                    publication,
                } => {
                    let implementation = checkpoint.implementation;
                    (
                        Some(source_identity),
                        Some(checkpoint),
                        Some(publication),
                        Some(implementation),
                    )
                }
                PriorOutputOrigin::NativeRestored(publication) => {
                    let implementation = publication.meaning().implementation;
                    (None, None, Some(publication), Some(implementation))
                }
            };
        let source = self
            .restoration_source(output_binding, runtime_authority, schema, scope)
            .expect("recovered binding is installed");
        let coordinate = super::super::ProductCoordinate {
            occurrence,
            generation,
        };
        if native_selected {
            if let Some(slot) = self.partition_index.at_generation(
                &source,
                occurrence,
                generation,
                source_partition_identity,
            ) {
                let present = self.recorded_at_partition_slot(
                    &source,
                    occurrence,
                    generation,
                    Some(source_partition_identity),
                    slot,
                );
                return present
                    .required_publication
                    .as_ref()
                    .zip(required_publication.as_ref())
                    .is_some_and(|(existing, selected)| existing.same_origin(selected))
                    || present.checkpoint_origin_commit()
                        == required_publication
                            .as_ref()
                            .map(|publication| publication.origin_commit());
            }
        } else if self
            .partition_index
            .latest(&source, coordinate, source_partition_identity)
            .is_some()
        {
            return false;
        }
        if self
            .partition_index
            .has_address(&source, coordinate, source_partition_identity)
        {
            return false;
        }
        let records = self
            .by_source
            .entry(source.clone())
            .or_default()
            .entry(occurrence)
            .or_default()
            .entry(generation)
            .or_default();
        let slot = records.len();
        let recorded = RecordedOutput {
            original_ready_key: None,
            coupled_completion: None,
            producing_implementation,
            required_publication,
            native_prior_checkpoint: checkpoint.map(
                super::super::native_prior_checkpoint::NativePriorCheckpointLocator::Recovered,
            ),
            computation_source: super::super::ComputationSourceEvidence::unavailable(),
            performed_origin: None,
            consumed_outputs: Arc::from([]),
            completed_handler_facts: None,
            completed_decision_reuse: None,
            prepared_input_reuse_key: None,
            native_output_witness: OnceLock::new(),
            mutable: Mutex::new(RecordedOutputMutable::new_prior(
                Some(worth_query_execution_contracts::facade::FullVerificationReason::CheckpointRestore),
                None,
                super::super::retained_computation::RecordedComputation::Absent(
                    PriorAbsence::Restored,
                ),
            )),
            settlement_identity: super::super::RecordedSettlementIdentity::retain(
                &source, coordinate, slot,
            ),
            correspondence,
            source_identity,
            source_partition_identity: Some(source_partition_identity),
            producer_dependency_identity,
            idempotency_key_identity,
        };
        let cell = Arc::new(OnceLock::new());
        assert!(cell.set(recorded).is_ok());
        records.push(cell);
        self.partition_index.insert(
            source,
            occurrence,
            generation,
            Some(source_partition_identity),
            slot,
        );
        self.live_occurrences.insert(occurrence);
        true
    }
}

mod court_doors_for_test;
