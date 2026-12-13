//! Reading rows out of the side a replay or an adoption takes them from,
//! as its actor would.

use std::collections::BTreeSet;

use worth_authz::{Audience, BranchAuthorization, RowRef};

use super::merge_touches::touched_rows;
use crate::Error;
use worth_relational::{directory_key, RowKey, RowSpace, Tx};

/// An inherited grant reaches the child only on the side where the child
/// and its owner edge exist. The target's own edits pass floor admission.
pub(super) fn read_protected(
    tx: &mut Tx,
    reader: Audience,
    side: &RowSpace,
    keys: &BTreeSet<RowKey>,
) -> Result<(), Error> {
    // Retired names retain their last holder even after its owner edge is gone.
    let mut rows = Vec::new();
    for row in touched_rows(keys, [side])? {
        if tx.schema().protects_group(row.entity().table())
            && side.get(&directory_key(row.entity()))?.is_some()
        {
            rows.push(row);
        }
    }
    if !rows.is_empty() {
        read_source(tx, reader, side, &rows)?;
    }
    Ok(())
}

/// Refuses unless `reader` may read every one of `rows` as `source` holds
/// them.
pub(super) fn read_source(
    tx: &mut Tx,
    reader: Audience,
    source: &RowSpace,
    rows: &[RowRef],
) -> Result<(), Error> {
    if tx.schema().has_floors() {
        tx.fence_group_access(reader)?;
    }
    let policy = tx.schema().policy().clone();
    tx.with_facts(|facts| {
        let at_source = facts.with_branch(source);
        let read =
            BranchAuthorization::all_from(policy).authorize_source_read(&at_source, reader, rows);
        at_source.settle().map(|()| read)
    })???;
    Ok(())
}
