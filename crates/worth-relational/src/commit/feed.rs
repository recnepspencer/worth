//! Feeding committed row changes to a head's indexes.

use worth_id::ScopeKey;

use crate::constraints::directory_key;
use crate::indexes::{IndexSet, IndexedChange};
use crate::rows::{DirectoryRow, RowChange, RowSpace};
use crate::schema::Schema;
use crate::Error;

/// The disclosure scope of the entity `change` belongs to, from whichever
/// side still has its directory row.
fn scope_of(rows: (&RowSpace, &RowSpace), change: &RowChange) -> Result<ScopeKey, Error> {
    let key = directory_key(change.key.entity());
    let found = match rows.1.get(&key)? {
        Some(row) => Some(row),
        None => rows.0.get(&key)?,
    };
    match found {
        Some(row) => Ok(DirectoryRow::decode(row.cell())?.scope),
        None => Ok(ScopeKey::new(0)),
    }
}

/// `indexes` with `changes` (from `rows.0` to `rows.1`) applied.
pub(crate) fn feed_indexes(
    schema: &Schema,
    mut indexes: IndexSet,
    rows: (&RowSpace, &RowSpace),
    changes: &[RowChange],
) -> Result<IndexSet, Error> {
    let mut watched = Vec::new();
    for change in changes {
        if !IndexSet::watches(schema, &change.key) {
            continue;
        }
        watched.push(IndexedChange {
            key: &change.key,
            before: change.before.as_ref().map(|row| row.cell().as_ref()),
            after: change.after.as_deref(),
            scope: scope_of(rows, change)?,
        });
    }
    indexes.apply(schema, &watched)?;
    Ok(indexes)
}
