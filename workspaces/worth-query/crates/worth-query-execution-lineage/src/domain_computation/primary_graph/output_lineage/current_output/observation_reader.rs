//! The outputs a reader at a retained observation selects.

use super::super::owned_selection::OutputPublicationSelection;
use super::*;
use crate::domain_computation::primary_graph::output_lineage::consumed_output::ConsumedOutputEvidence;
use worth_relational::facade::mvcc::CompanionPreflightStop;

/// One retained output as a retained observation selects it. Holding it
/// keeps its lineage row. The row is the latest one at or before the
/// observation that retention still holds, so its reader verifies it at
/// that observation before using it.
pub struct ObservedRetainedOutput {
    pub binding: TypeId,
    pub stable: super::super::PublishedStableLineage,
    pub facts: Option<super::super::ComparableSourceFacts>,
    pub consumed_outputs: Arc<[ConsumedOutputEvidence]>,
    pub verification_requirement:
        Option<worth_query_execution_contracts::facade::FullVerificationReason>,
    pub native_output_witness: Option<Arc<OnceLock<super::super::SealedNativeOutputWitness>>>,
}

impl WorthQueryApplicationOutputLineage {
    /// The latest output of each binding at or before `observation`, through
    /// the origins of its branch occurrence. Each lookup is reserved on the
    /// reader's meter before it reads.
    pub fn outputs_at_observation(
        &self,
        runtime_authority: u64,
        schema: &ApplicationSchemaBindingIdentity,
        scope: worth_query_execution_contracts::facade::WorthQueryOperationScopeEntityBinding,
        observation: &worth_runtime_world::facade::ProductBranchObservation,
        output_bindings: &[TypeId],
        source_partition_identity: [u8; 32],
        execution: &worth_execution::ExecutionRequest<'_, '_>,
        selection: &OutputPublicationSelection<'_>,
    ) -> Result<Vec<ObservedRetainedOutput>, CompanionPreflightStop> {
        let mut outputs = Vec::new();
        for output_binding in output_bindings {
            let source = SemanticSource {
                runtime_authority,
                schema: schema.clone(),
                scope,
                output_binding: self
                    .binding_identity(*output_binding)
                    .expect("output family binding is installed"),
            };
            if !self.by_source.contains_key(&source) {
                continue;
            }
            let mut coordinate = ProductCoordinate {
                occurrence: observation.lifecycle_incarnation(),
                generation: observation.reference_generation().get(),
            };
            loop {
                execution
                    .consult()
                    .map_err(|stop| CompanionPreflightStop::Execution(stop.into()))?;
                let cell = self
                    .partition_index
                    .latest_admitted_matching(
                        execution,
                        &source,
                        coordinate,
                        source_partition_identity,
                        |generation, slot| {
                            selection.admits(
                                execution,
                                self.recorded_at_partition_slot(
                                    &source,
                                    coordinate.occurrence,
                                    generation,
                                    Some(source_partition_identity),
                                    slot,
                                ),
                            )
                        },
                    )?
                    .map(|(generation, slot)| {
                        self.cell_at_partition_slot(
                            &source,
                            coordinate.occurrence,
                            generation,
                            Some(source_partition_identity),
                            slot,
                        )
                    });
                if let Some((cell, recorded)) = cell.and_then(|cell| Some((cell, cell.get()?))) {
                    if !self.implementation_is_current(recorded) {
                        break;
                    }
                    let completed = recorded
                        .completed_computation_record()
                        .ok_or(CompanionPreflightStop::SelectedSourceMismatch)?;
                    outputs.push(ObservedRetainedOutput {
                        binding: *output_binding,
                        stable: super::super::PublishedStableLineage::selected_at(
                            cell,
                            observation,
                        ),
                        facts: recorded
                            .observed_source_facts()
                            .and_then(|facts| facts.for_comparison())
                            .filter(|facts| !facts.is_empty()),
                        consumed_outputs: Arc::clone(&recorded.consumed_outputs),
                        verification_requirement: recorded.verification_requirement(),
                        native_output_witness: completed
                            .native_output_witness_cell()
                            .map(Arc::clone),
                    });
                    break;
                }
                let Some(parent) = self.origins.get(&coordinate.occurrence).copied() else {
                    break;
                };
                coordinate = parent;
            }
        }
        Ok(outputs)
    }
}
