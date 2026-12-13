//! A three-way merge chooses intent. Recreate producer-owned links, names
//! and rows from that intent in the same settlement as an ordinary edit.
use crate::Error;
use std::collections::BTreeSet;
use worth_id::SchemaAspectId;
use worth_relational::{
    directory_key, is_lineage_row, ClusterSpec, Record, RowKey, RowMergeMode, RowSpace, Schema,
    RESERVED_CLUSTERS,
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
        if schema.emitted_row(key) || output || ClusterSpec::of(key)?.merge != RowMergeMode::Raw {
            continue;
        }
        if is_lineage_row(key) && generated(key, heads)? {
            continue;
        }
        merged.insert(*key);
        if !target_descends && key.bundled() {
            merged.insert(directory_key(key.entity()));
        }
    }
    Ok(merged)
}

fn generated(key: &RowKey, heads: [&RowSpace; 2]) -> Result<bool, Error> {
    let mut found = false;
    for head in heads {
        if let Some(row) = head.get(key)? {
            if Record::decode(row.cell())?.owner().is_none() {
                return Ok(false);
            }
            found = true;
        }
    }
    Ok(found)
}
