//! Declared record and adjacency demand before preparation reads substrate.
use crate::storage::residency::{probe_head, RelationalResidencyDemandFailure};
use crate::transactions::data::{EntityMutationIntent, ExistingRecordTarget, MutationIntent};
use std::collections::BTreeSet;
use worth_relational_contracts::internal_port::mvcc::transaction::staging::RelationalTransactionStagingDenialOwnerPort as _;
use worth_relational_mutation::internal_port::mvcc::transaction::footprint::client_keys::RelationalTransactionFootprintOwnerPort as _;
use worth_relational_mutation::internal_port::mvcc::transaction::footprint::RelationalTransactionFootprintOwnerPort as _;

impl super::BranchBoundRelationalTransaction {
    pub(crate) fn demand_preparation_regions(
        &self,
        execution: &worth_execution::ExecutionRequest<'_, '_>,
        symbols: &crate::runtime::RuntimeSymbolTable,
        indexes: &crate::runtime::state::RuntimeIndexDefinitionReadBinding,
        mirror: &crate::runtime::MirrorResidencyDemandBinding,
    ) -> Result<(), crate::transactions::data::TransactionCommitError> {
        self.demand_preparation_inputs(execution, symbols, indexes)?;
        self.demand_declared_regions(execution, symbols, mirror)
            .map_err(|failure| {
                crate::authority::commit::preparation::storage_read_denial(&self.basis, failure)
            })
    }

    pub(crate) fn demand_preparation_inputs(
        &self,
        execution: &worth_execution::ExecutionRequest<'_, '_>,
        symbols: &crate::runtime::RuntimeSymbolTable,
        indexes: &crate::runtime::state::RuntimeIndexDefinitionReadBinding,
    ) -> Result<(), crate::transactions::data::TransactionCommitError> {
        let mut raw = BTreeSet::new();
        if symbols.has_cold_pages() && self.client_key_symbol_policy.interns_requested_strings() {
            for intent in self.batches().iter().flat_map(|batch| &batch.intents) {
                intent
                    .collect_raw_client_keys(&mut raw, execution.allocation_policy())
                    .map_err(|denial| {
                        crate::transactions::data::TransactionCommitError::conflict(
                            super::RelationalTransactionStagingDenial::from(denial).into_conflict(),
                        )
                    })?;
            }
            self.footprint
                .collect_raw_client_keys(&mut raw, execution.allocation_policy())
                .map_err(|denial| {
                    crate::transactions::data::TransactionCommitError::conflict(
                        denial.into_conflict(),
                    )
                })?;
        }
        let admitted = (|| {
            indexes.demand_checkpoint_image(execution)?;
            for value in raw {
                symbols.demand_text(execution, &value)?;
            }
            Ok(())
        })();
        admitted.map_err(|failure| {
            crate::authority::commit::preparation::storage_read_denial(&self.basis, failure)
        })?;
        crate::authority::commit::preparation::demand_mutation_inputs(
            execution,
            &self.basis,
            symbols,
            self.batches().iter().flat_map(|batch| &batch.intents),
            &self.footprint,
        )
    }

    fn demand_declared_regions(
        &self,
        execution: &worth_execution::ExecutionRequest<'_, '_>,
        symbols: &crate::runtime::RuntimeSymbolTable,
        mirror: &crate::runtime::MirrorResidencyDemandBinding,
    ) -> Result<(), RelationalResidencyDemandFailure> {
        let root = self.basis.root_read();
        let mut partitions = self.footprint.validation_partitions();
        // A new schema carrier reframes every retained region, including
        // unchanged records. Admit those contents during the operation;
        // capture itself must never reconstruct a missing member.
        let reframes_schema = self.schema_authority_input.as_ref().is_some_and(|input| {
            crate::schema::data::schema_authority_snapshot_digest_bytes(
                input.target_schema_authority(),
            ) != root.schema_authority().authority_digest()
                || input.descriptor_semantics_version()
                    != root.schema_authority().descriptor_semantics_version()
        });
        if reframes_schema {
            partitions.extend(root.partition_ids_iter());
        }
        let mut relations = BTreeSet::new();
        for intent in self.batches().iter().flat_map(|batch| &batch.intents) {
            intent.seed_touched_partitions(&mut partitions);
        }
        for intent in self.batches().iter().flat_map(|batch| &batch.intents) {
            match intent.existing_record_target() {
                Some(ExistingRecordTarget::Relation(id)) => {
                    relations.insert(id);
                }
                Some(ExistingRecordTarget::Entity(id))
                    if matches!(
                        intent,
                        MutationIntent::Entity(
                            EntityMutationIntent::Delete(_) | EntityMutationIntent::Replace(_)
                        )
                    ) =>
                {
                    let (outgoing, incoming) = root.demand_entity_adjacency(execution, id)?;
                    relations.extend(outgoing);
                    relations.extend(incoming);
                }
                _ => {}
            }
        }
        let selected = self.basis.symbol_admitted_projection(symbols);
        for id in relations {
            partitions.insert(id.partition_id);
            let endpoints = probe_head(execution, &selected, |round| {
                round
                    .get_current_partition(id.partition_id)?
                    .relation(id)?
                    .extra()
                    .endpoints
                    .clone()
            })?;
            if let Some(endpoints) = endpoints {
                partitions.insert(endpoints.source.partition_id);
                partitions.insert(endpoints.target.partition_id);
            }
        }
        if reframes_schema {
            mirror.demand_full(
                execution,
                symbols,
                self.basis.identity().branch_id(),
                partitions.iter().copied(),
            )?;
            root.demand_regions_full(execution, symbols, partitions)
        } else {
            // A cold region too large for its Head pool is prepared under
            // sparse custody and publishes layered: its mirror entry is
            // replaced, never warmed.
            self.basis
                .demand_input_regions(execution, symbols, partitions.iter().copied())?;
            let selected =
                crate::branch::root_selection::SelectedRelationalBranchState::from_admitted_basis(
                    &self.basis,
                );
            mirror.demand_head(
                execution,
                symbols,
                self.basis.identity().branch_id(),
                partitions
                    .into_iter()
                    .filter(|id| !selected.holds_sparse_custody(*id)),
            )
        }
    }
}
