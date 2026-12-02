//! A settlement's coupled sources come from its staged candidate, before its
//! commit exists: the entities the candidate writes, read from Native's write
//! footprint and the endpoints of existing relations it explicitly retires.
//! Selecting them needs no post-commit currentness.
use worth_execution::ExecutionRequest;
use worth_relational::facade::change_source::RelationalObservationReadDenial;
use worth_relational::facade::identity::EntityId;
use worth_relational::facade::mvcc::{
    BranchBoundRelationalTransaction, RelationalTransactionWriteLocus as Write,
};
use worth_relational::facade::runtime::RelationalRuntime;
use worth_relational::facade::transactions::{EntityReference, RecordRef};

/// Every entity the staged settlement writes, ascending and once: each
/// existing entity it edits or retires, each identity it carries in from
/// another branch, each such endpoint of a relation it creates, and both
/// endpoints of each existing relation it retires, read from the transaction's
/// immutable basis. These are the sources whose current
/// owners Native readmits for the settlement, so the producers coupled into it
/// are exactly those of outputs scoped on a record the merge changes.
///
/// A record the settlement creates fresh (no carried identity) owns no output
/// on the target yet.
///
/// Complexity: one pass over staged intents, O(w log w) for the collected
/// write loci and retired endpoints, and one region-local basis lookup per
/// distinct explicitly retired relation.
pub fn settlement_coupled_sources(
    execution: &ExecutionRequest<'_, '_>,
    runtime: &RelationalRuntime,
    transaction: &BranchBoundRelationalTransaction,
) -> Result<Vec<EntityId>, RelationalObservationReadDenial> {
    let mut sources = Vec::with_capacity(transaction.footprint().writes().len());
    let observation = transaction.basis().observation();
    let retired = transaction
        .staged_relation_deletions()
        .collect::<std::collections::BTreeSet<_>>();
    for relation in retired {
        if let Some(record) =
            runtime.relation_record_at_observation(execution, &observation, relation)?
        {
            sources.extend([record.source, record.target]);
        }
    }
    for write in transaction.footprint().writes() {
        match write {
            Write::Existing(RecordRef::Entity(entity)) => sources.push(*entity),
            Write::Existing(RecordRef::Relation(_)) => {}
            Write::CreatedEntity(created) => sources.extend(carried(&created.client_key)),
            Write::CreatedRelation(created) => {
                for endpoint in [&created.source, &created.target] {
                    match endpoint {
                        EntityReference::Existing(entity) => sources.push(*entity),
                        EntityReference::Created(created) => {
                            sources.extend(carried(&created.client_key));
                        }
                    }
                }
            }
        }
    }
    sources.sort_unstable();
    sources.dedup();
    Ok(sources)
}

/// The entity a carried creation key names.
fn carried(key: &worth_relational::facade::symbols::ClientKey) -> Option<EntityId> {
    match key.carried_record()? {
        RecordRef::Entity(entity) => Some(entity),
        RecordRef::Relation(_) => None,
    }
}
