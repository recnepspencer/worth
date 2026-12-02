//! A settlement's coupled sources come from its staged candidate, before its
//! commit exists: the entities the candidate writes, read from Native's write
//! footprint. Selecting them needs no post-commit currentness.
use worth_relational::facade::identity::EntityId;
use worth_relational::facade::mvcc::{
    BranchBoundRelationalTransaction, RelationalTransactionWriteLocus as Write,
};
use worth_relational::facade::transactions::{EntityReference, RecordRef};

/// Every entity the staged settlement writes, ascending and once: each
/// existing entity it edits or retires, each identity it carries in from
/// another branch, and each such endpoint of a relation it creates. These are
/// the sources whose current owners Native readmits for the settlement, so the
/// producers coupled into it are exactly those of outputs scoped on a record
/// the merge changes.
///
/// A record the settlement creates fresh (no carried identity) owns no output
/// on the target yet. A relation it edits names its own record, not a source,
/// as for an authored edit.
///
/// Complexity: O(w log w) for `w` the candidate's write footprint (the merge
/// diff). It reads nothing the target retains, so it is independent of how
/// many outputs the target holds.
pub fn settlement_coupled_sources(transaction: &BranchBoundRelationalTransaction) -> Vec<EntityId> {
    let mut sources = Vec::with_capacity(transaction.footprint().writes().len());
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
    sources
}

/// The entity a carried creation key names.
fn carried(key: &worth_relational::facade::symbols::ClientKey) -> Option<EntityId> {
    match key.carried_record()? {
        RecordRef::Entity(entity) => Some(entity),
        RecordRef::Relation(_) => None,
    }
}
