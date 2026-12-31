//! Program assembly: the table every stored row of a program lives in,
//! claimed once. An entity, an identified relation's edge rows and a keyed
//! record each live in a table of their own, derived from a persisted
//! name; no two of them, and none of them and a WORTH system table, may
//! share one, or their rows would be read as each other's.

use std::collections::BTreeMap;

use worth_id::{SystemTable, TableId};

use super::parts::ProgramParts;
use crate::{decl::RecordPlacement, Error};

/// Refuses the first declaration whose table another declaration, or a
/// system table, already holds.
pub(super) fn claim_tables(parts: &ProgramParts) -> Result<(), Error> {
    let mut tables: BTreeMap<TableId, String> = (SystemTable::ALL.into_iter())
        .map(|system| (system.table(), format!("the WORTH system table {system:?}")))
        .collect();
    let entities = (parts.entities.iter()).map(|entity| (entity.table(), entity.name()));
    let edges = (parts.relations.iter())
        .filter(|relation| relation.is_identifiable())
        .map(|relation| (relation.table(), relation.name()));
    let records = (parts.records.iter())
        .filter(|record| matches!(record.placement(), RecordPlacement::Keyed { .. }))
        .map(|record| (record.table(), record.name()));
    for (table, name) in entities
        .chain(parts.settled.iter().map(|s| (s.layout().table(), s.name())))
        .chain(edges)
        .chain(records)
    {
        if let Some(first) = tables.insert(table, name.to_owned()) {
            return Err(Error::TableCollision {
                first,
                second: name.to_owned(),
            });
        }
    }
    Ok(())
}
