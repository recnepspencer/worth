//! Owned output descriptors become visible only when Native selects their origin.
use super::owned_selection::OutputPublicationSelection;
use super::*;
use crate::domain_computation::primary_graph::{
    application_checkpoint::decode_checkpoint_computation,
    application_output_demand::{
        WorthQueryAcceptedOutputCheckpointIdentity, WorthQueryReadmittedAcceptedOutput,
    },
    application_query::WorthQueryCheckpointSourceIdentity,
    WorthQueryOutputDemandDenial, WorthQueryOutputDemandDenialKind,
};
use worth_query_execution_contracts::facade::WorthQueryOperationScopeEntityBinding as Scope;
use worth_relational::facade::{history::CommitId, mvcc::CompanionPreflightStop as Stop};
use worth_runtime_world::facade::ProductBranchObservation;

type OwnedRoute = (String, Scope, [u8; 32]);
type OriginKey = (CommitId, Scope, [u8; 32]);

#[derive(Default)]
pub(super) struct OwnedOutputCheckpoints {
    by_origin: BTreeMap<OriginKey, Vec<Arc<WorthQueryReadmittedAcceptedOutput>>>,
    routes: BTreeSet<OwnedRoute>,
}

impl WorthQueryApplicationOutputLineage {
    /// Retain coupled settlements by their owned origin for Native navigation
    /// and return the accepted checkpoints for optional durable retention.
    pub fn retain_owned_settlement_checkpoints<'a>(
        &mut self,
        settlements: impl Iterator<Item = &'a RecordedSettlementIdentity>,
    ) -> Result<Vec<WorthQueryAcceptedOutputCheckpointIdentity>, WorthQueryOutputDemandDenial> {
        let mut checkpoints = Vec::new();
        for settlement in settlements {
            let Some(output) = self.capture_checkpoint_output(settlement, false)? else {
                continue;
            };
            self.index_owned_checkpoint(&output).map_err(|_| {
                WorthQueryOutputDemandDenial::new(
                    WorthQueryOutputDemandDenialKind::RetainedBasisUnavailable,
                    "coupled owned output checkpoint",
                )
            })?;
            checkpoints.push(output.checkpoint);
        }
        Ok(checkpoints)
    }

    /// Keep the descriptor of an installed owned family by its Native origin.
    /// A non-owned checkpoint stays in its own branch's lineage.
    pub(super) fn index_owned_checkpoint(
        &mut self,
        row: &WorthQueryReadmittedAcceptedOutput,
    ) -> Result<bool, Stop> {
        let Some((family, _)) = self
            .checkpoint_family_role(row.correspondence.binding_type())
            .map_err(|_| Stop::SelectedSourceMismatch)?
        else {
            return Ok(false);
        };
        if !self.owned_families.contains(family) {
            return Ok(false);
        }
        let commit = row
            .checkpoint
            .origin_commit
            .ok_or(Stop::SelectedSourceMismatch)?;
        let key = (
            commit,
            row.checkpoint.scope,
            row.checkpoint.source_partition,
        );
        let route = (family.to_owned(), key.1, key.2);
        self.owned_checkpoints.routes.insert(route);
        let rows = self.owned_checkpoints.by_origin.entry(key).or_default();
        if let Some(prior) = rows.iter_mut().find(|prior| {
            prior.checkpoint.producer == row.checkpoint.producer
                && prior.checkpoint.source == row.checkpoint.source
        }) {
            // A prepared seed may later acquire its authenticated facts.
            if prior.checkpoint.producer_facts.is_none() && row.checkpoint.producer_facts.is_some()
            {
                *prior = Arc::new(row.clone());
            }
        } else {
            rows.push(Arc::new(row.clone()));
        }
        Ok(true)
    }

    pub(super) fn recovered_owned_routes(&self) -> impl Iterator<Item = &OwnedRoute> {
        self.owned_checkpoints.routes.iter()
    }

    pub fn readmit_selected_owned_output(
        &mut self,
        execution: &worth_execution::ExecutionRequest<'_, '_>,
        runtime_authority: u64,
        schema: &ApplicationSchemaBindingIdentity,
        observation: &ProductBranchObservation,
        selection: &OutputPublicationSelection<'_>,
    ) -> Result<bool, Stop> {
        let OutputPublicationSelection::Owned {
            publication: Some(publication),
            ..
        } = selection
        else {
            return Ok(false);
        };
        let meaning = publication.meaning();
        let scope = Scope::from_entity(meaning.source_scope);
        let partition = *meaning.source_partition.bytes();
        let key = (publication.origin_commit(), scope, partition);
        let Some(rows) = self.owned_checkpoints.by_origin.get(&key) else {
            return Ok(false);
        };
        let mut selected = None;
        for row in rows {
            execution
                .consult()
                .map_err(|cause| Stop::Execution(cause.into()))?;
            if selection.admits_checkpoint(execution, &row.checkpoint)? {
                selected = Some(Arc::clone(row));
                break;
            }
        }
        let Some(row) = selected else {
            return Ok(false);
        };
        let binding = row
            .correspondence
            .binding_type()
            .ok_or(Stop::SelectedSourceMismatch)?;
        let source = self
            .restoration_source(binding, runtime_authority, schema.clone(), scope)
            .ok_or(Stop::SelectedSourceMismatch)?;
        let coordinate = ProductCoordinate {
            occurrence: observation.lifecycle_incarnation(),
            generation: observation.reference_generation().get(),
        };
        if let Some(slot) = self.partition_index.at_generation(
            &source,
            coordinate.occurrence,
            coordinate.generation,
            partition,
        ) {
            return selection.admits(
                execution,
                self.recorded_at_partition_slot(
                    &source,
                    coordinate.occurrence,
                    coordinate.generation,
                    Some(partition),
                    slot,
                ),
            );
        }
        if self
            .partition_index
            .has_address(&source, coordinate, partition)
        {
            return Ok(false);
        }
        let checkpoint = &row.checkpoint;
        let source_identity = RecordedSourceIdentity::Checkpoint(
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
            return Ok(self
                .record_restoration(
                    binding,
                    runtime_authority,
                    schema.clone(),
                    scope,
                    observation,
                    Arc::clone(&row.correspondence),
                    source_identity,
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
        Ok(self.record_prior_output(
            binding,
            runtime_authority,
            schema.clone(),
            scope,
            coordinate.occurrence,
            coordinate.generation,
            Arc::clone(&row.correspondence),
            restoration::PriorOutputOrigin::SelectedCheckpoint {
                source_identity,
                checkpoint: checkpoint.clone(),
                publication: publication.clone(),
            },
            partition,
            checkpoint.producer_dependency,
            checkpoint.idempotency_key,
        ))
    }
}

#[cfg(test)]
mod tests;
