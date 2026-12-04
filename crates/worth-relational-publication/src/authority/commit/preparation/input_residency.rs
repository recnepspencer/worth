//! Admit declared record and endpoint rows before a draft can issue identities.
use std::collections::{BTreeMap, BTreeSet};
use worth_relational_branch::internal_port::branch::basis::AdmittedRelationalBranchBasis;
use worth_relational_contracts::internal_port as contracts;
use worth_relational_mutation::internal_port::mvcc::transaction::footprint::{
    RelationalTransactionFootprint, RelationalTransactionFootprintOwnerPort as _,
    RelationalTransactionReadLocus, RelationalTransactionWriteLocus,
};
use worth_relational_storage::internal_port::storage::overlay::current_access::CurrentPartitionAccess;
use worth_relational_storage::internal_port::storage::residency::{
    probe_head, sparse_lease::SparseNeed, RegionRecordLocus, RelationalResidencyDemandFailure,
};

use contracts::identity::data::primitives::PartitionId;
use contracts::identity::data::record_ids::RelationId;
use contracts::transactions::data::intents::mutation_intent::{
    MutationIntent, RelationMutationIntent,
};
use contracts::transactions::data::outcomes::transaction_commit_error::TransactionCommitError;
use contracts::transactions::data::primitives::{EntityReference, RecordRef};
use worth_relational_storage::internal_port::runtime::state::subsystems::services::symbol_table::RuntimeSymbolTable;

/// Definite reads come from the staged footprint. Only discovered reads use
/// a provisional probe and can cause a candidate to abandon identities.
pub fn demand_mutation_inputs<'intent>(
    execution: &worth_execution::ExecutionRequest<'_, '_>,
    basis: &AdmittedRelationalBranchBasis,
    symbols: &RuntimeSymbolTable,
    intents: impl IntoIterator<Item = &'intent MutationIntent>,
    footprint: &RelationalTransactionFootprint,
) -> Result<(), TransactionCommitError> {
    let mut partitions = footprint.validation_partitions();
    let mut rows = InputRows::default();
    for read in footprint.reads() {
        if let RelationalTransactionReadLocus::Existing(record) = read {
            rows.record(record);
        }
    }
    for write in footprint.writes() {
        match write {
            RelationalTransactionWriteLocus::Existing(record) => {
                rows.record(record);
                if let RecordRef::Relation(id) = record {
                    rows.relations.insert(*id);
                }
            }
            RelationalTransactionWriteLocus::CreatedRelation(relation) => {
                rows.endpoint(&relation.source);
                rows.endpoint(&relation.target);
            }
            RelationalTransactionWriteLocus::CreatedEntity(_) => {}
        }
    }
    for intent in intents {
        intent.seed_touched_partitions(&mut partitions);
        if let MutationIntent::Relation(RelationMutationIntent::UpdateEndpoints(edit)) = intent {
            rows.endpoint(&edit.source);
            rows.endpoint(&edit.target);
        }
    }
    let denied = |failure| {
        worth_relational_branch::internal_port::authority::commit::preparation::storage_denial::storage_read_denial(basis, failure)
    };
    basis
        .demand_input_regions(execution, symbols, partitions)
        .map_err(denied)?;
    let read = basis.symbol_admitted_projection(symbols);
    let relations = std::mem::take(&mut rows.relations);
    rows.admit(execution, &read).map_err(denied)?;

    // Updating a relation republishes its incidence revision even when both
    // endpoints stay the same. The mutation needs the predecessor buckets
    // of those endpoints, including memberships of every other relation.
    let mut endpoints = InputRows::default();
    for id in relations {
        let existing = probe_head(execution, &read, |round| {
            round
                .get_current_partition(id.partition_id)?
                .relation(id)?
                .extra()
                .endpoints
                .clone()
        })
        .map_err(denied)?;
        if let Some(existing) = existing {
            endpoints.record(&RecordRef::Entity(existing.source));
            endpoints.record(&RecordRef::Entity(existing.target));
        }
    }
    endpoints.admit(execution, &read).map_err(denied)
}

#[derive(Default)]
struct InputRows {
    slots: BTreeMap<PartitionId, BTreeSet<SparseNeed>>,
    relations: BTreeSet<RelationId>,
}

impl InputRows {
    fn record(&mut self, record: &RecordRef) {
        let (partition, locus) = match record {
            RecordRef::Entity(id) => (id.partition_id, RegionRecordLocus::entity(*id)),
            RecordRef::Relation(id) => (id.partition_id, RegionRecordLocus::relation(*id)),
        };
        self.slots
            .entry(partition)
            .or_default()
            .insert(SparseNeed::Slot(locus.domain, locus.slot));
    }

    fn admit(
        self,
        execution: &worth_execution::ExecutionRequest<'_, '_>,
        read: &impl CurrentPartitionAccess,
    ) -> Result<(), RelationalResidencyDemandFailure> {
        for (partition, needs) in self.slots {
            read.demand_sparse_partition(
                execution,
                partition,
                &needs.into_iter().collect::<Vec<_>>(),
            )?;
        }
        Ok(())
    }

    fn endpoint(&mut self, endpoint: &EntityReference) {
        if let EntityReference::Existing(id) = endpoint {
            self.record(&RecordRef::Entity(*id));
        }
    }
}
