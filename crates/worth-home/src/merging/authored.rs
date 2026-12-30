//! A three-way merge chooses intent. Recreate producer-owned links, names
//! and rows from that intent in the same settlement as an ordinary edit.
use crate::Error;
use std::collections::BTreeSet;
use worth_id::SchemaAspectId;
use worth_relational::{
    directory_key, is_lineage_row, NameHolder, Record, RowKey, RowSpace, Schema, RESERVED_CLUSTERS,
};

pub(super) fn select(
    schema: &Schema,
    keys: &BTreeSet<RowKey>,
    derived: &BTreeSet<SchemaAspectId>,
    target_descends: bool,
    heads: [&RowSpace; 2],
) -> Result<BTreeSet<RowKey>, Error> {
    let mut merged = BTreeSet::new();
    for key in keys {
        let output = key.cluster() < RESERVED_CLUSTERS && derived.contains(&key.aspect());
        if schema.emitted_row(key) || output || !schema.merges_raw(key)? {
            continue;
        }
        if is_lineage_row(key) && generated(schema, key, heads)? {
            continue;
        }
        merged.insert(*key);
        if !target_descends && key.bundled() {
            merged.insert(directory_key(key.entity()));
        }
    }
    Ok(merged)
}

fn generated(schema: &Schema, key: &RowKey, heads: [&RowSpace; 2]) -> Result<bool, Error> {
    let mut found = false;
    for head in heads {
        if let Some(row) = head.get(key)? {
            // Authored names also retain the disclosure owner after deletion.
            // The holder table decides whether a producer recreates this record.
            let record = Record::decode(row.cell())?;
            if record.owner().is_none()
                || !matches!(record.state.holder(),NameHolder::Entity(id) if schema.emitted(id.table()))
            {
                return Ok(false);
            }
            found = true;
        }
    }
    Ok(found)
}
