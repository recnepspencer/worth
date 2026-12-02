//! A settlement's coupled sources come from its staged candidate, before its
//! commit exists: the entities the candidate writes, read from Native's write
//! footprint and the old and new endpoints of relations it deletes or retargets.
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
/// another branch, each such endpoint of a relation it creates, and the
/// endpoints of relations it deletes or retargets, including those read from
/// the transaction's immutable basis. These are the sources whose current
/// owners Native readmits for the settlement, so the producers coupled into it
/// are exactly those of outputs scoped on a record the merge changes.
///
/// A record the settlement creates fresh (no carried identity) owns no output
/// on the target yet.
///
/// Complexity: one pass over staged intents, O(w log w) for the collected
/// write loci and retired endpoints, and one region-local basis lookup per
/// distinct deleted or retargeted relation.
pub fn settlement_coupled_sources(
    execution: &ExecutionRequest<'_, '_>,
    runtime: &RelationalRuntime,
    transaction: &BranchBoundRelationalTransaction,
) -> Result<Vec<EntityId>, RelationalObservationReadDenial> {
    let mut sources = Vec::with_capacity(transaction.footprint().writes().len());
    let observation = transaction.basis().observation();
    let mut prior_relations = std::collections::BTreeSet::new();
    for (relation, endpoints) in transaction.staged_relation_endpoint_changes() {
        prior_relations.insert(relation);
        if let Some(endpoints) = endpoints {
            sources.extend(endpoints.into_iter().filter_map(endpoint_source));
        }
    }
    for relation in prior_relations {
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
                sources.extend(
                    [&created.source, &created.target]
                        .into_iter()
                        .filter_map(endpoint_source),
                );
            }
        }
    }
    sources.sort_unstable();
    sources.dedup();
    Ok(sources)
}

fn endpoint_source(endpoint: &EntityReference) -> Option<EntityId> {
    match endpoint {
        EntityReference::Existing(entity) => Some(*entity),
        EntityReference::Created(created) => carried(&created.client_key),
    }
}

/// The entity a carried creation key names.
fn carried(key: &worth_relational::facade::symbols::ClientKey) -> Option<EntityId> {
    match key.carried_record()? {
        RecordRef::Entity(entity) => Some(entity),
        RecordRef::Relation(_) => None,
    }
}
