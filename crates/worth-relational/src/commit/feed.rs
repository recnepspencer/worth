//! Feeding committed row changes to a head's indexes.

use worth_id::ScopeKey;

use crate::indexes::{IndexSet, IndexedChange};
use crate::rows::{directory_key, DirectoryRow, RowChange, RowSpace};
use crate::schema::{IndexDecl, Schema};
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
    let text = |key: &crate::rows::RowKey| {
        schema
            .indexes()
            .iter()
            .any(|decl| matches!(decl, IndexDecl::Text { aspect, .. } if *aspect == key.aspect()))
    };
    let moved = crate::rows::scope_updates(rows.0, changes, text)?;
    for change in changes.iter().chain(&moved) {
        if !IndexSet::watches(schema, &change.key) {
            continue;
        }
        watched.push(IndexedChange {
            key: &change.key,
            before: change.before.as_ref().map(|row| row.cell().as_ref()),
            after: change.after.as_deref(),
            // Measured membership uses both projection images. Neither side's
            // visibility can be inferred from the surviving directory row.
            text_scope: text(&change.key)
                .then(|| scope_of(rows, change))
                .transpose()?,
        });
    }
    // A rekey has two physical rows but one posting per entity and
    // value. Retire old keys before installing any destination keys,
    // even when the destination cluster sorts first.
    watched.sort_by_key(|change| change.after.is_some());
    indexes.apply(schema, &watched)?;
    Ok(indexes)
}
