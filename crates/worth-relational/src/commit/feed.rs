//! Feeding committed row changes to a head's indexes.

use worth_id::ScopeKey;

use crate::constraints::{directory_key, Placement};
use crate::indexes::{IndexSet, IndexedChange};
use crate::rows::{RowChange, RowSpace};
use crate::schema::Schema;
use crate::Error;

/// The disclosure scope of the entity `change` belongs to, from whichever
/// side still has its directory row.
fn scope_of(rows: (&RowSpace, &RowSpace), change: &RowChange) -> Result<ScopeKey, Error> {
    let key = directory_key(change.key.entity());
    match rows.1.get(&key).or_else(|| rows.0.get(&key)) {
        Some(row) => Ok(Placement::decode(row.cell())?.scope),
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
    for change in changes {
        if !IndexSet::watches(schema, &change.key) {
            continue;
        }
        indexes.apply(
            schema,
            &IndexedChange {
                key: &change.key,
                before: change.before.as_ref().map(|row| &row.cell()[..]),
                after: change.after.as_deref(),
                scope: scope_of(rows, change)?,
            },
        )?;
    }
    Ok(indexes)
}
