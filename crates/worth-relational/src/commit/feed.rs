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
    let mut moved = crate::rows::scope_updates(rows.0, changes, text)?;
    // Reparenting changes a partition even if the index key itself is unchanged.
    let mut changed_keys = None;
    for change in changes
        .iter()
        .filter(|c| c.key.bundled() && c.before.is_some() && c.after.is_some())
    {
        for decl in schema.indexes() {
            let aspect = decl.aspect();
            if schema.index_owner(aspect) != Some(change.key.aspect()) {
                continue;
            }
            let key = crate::rows::RowKey::new(
                change.key.scope(),
                change.key.cluster(),
                change.key.entity(),
                aspect,
            );
            let keys = changed_keys.get_or_insert_with(|| {
                changes
                    .iter()
                    .map(|c| c.key)
                    .collect::<std::collections::BTreeSet<_>>()
            });
            if !keys.contains(&key)
                && let Some(before) = rows.0.get(&key)?
            {
                moved.push(RowChange {
                    key,
                    after: Some(before.cell().clone()),
                    before: Some(before),
                    phase: change.phase,
                });
            }
        }
    }
    for change in changes.iter().chain(&moved) {
        if !IndexSet::watches(schema, &change.key) {
            continue;
        }
        let mut owners = [None, None];
        if let Some(owner) = schema.index_owner(change.key.aspect()) {
            let key = crate::rows::RowKey::new(
                change.key.scope(),
                change.key.cluster(),
                change.key.entity(),
                owner,
            );
            for (at, space) in owners.iter_mut().zip([rows.0, rows.1]) {
                *at = space
                    .get(&key)?
                    .and_then(|atom| crate::rows::named(atom.cell()));
            }
        }
        watched.push(IndexedChange {
            owners,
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
    indexes.apply(schema, &watched, |_| true)?;
    Ok(indexes)
}
