//! Feeding committed row changes to a head's indexes.

use worth_id::ScopeKey;

use crate::indexes::{IndexSet, IndexedChange};
use crate::rows::{directory_key, Atom, DirectoryRow, RowChange, RowSpace, StoredCell};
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
        None => Ok(ScopeKey::DEFAULT),
    }
}

/// `indexes` with `changes` (from `rows.0` to `rows.1`) applied.
pub(crate) fn feed_indexes(
    schema: &Schema,
    mut indexes: IndexSet,
    rows: (&RowSpace, &RowSpace),
    changes: &[RowChange],
) -> Result<IndexSet, Error> {
    let mut images = Vec::new();
    let text = |key: &crate::rows::RowKey| {
        schema
            .indexes()
            .iter()
            .any(|decl| matches!(decl, IndexDecl::Text { aspect, .. } if *aspect == key.aspect()))
    };
    let mut moved = crate::rows::scope_updates(rows.0, changes, text)?;
    // Reparenting changes a partition even if the index key itself is unchanged.
    let mut keys: std::collections::BTreeSet<_> =
        changes.iter().chain(&moved).map(|c| c.key).collect();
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
            if keys.insert(key)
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
        // An index reads values, so a spilled field it watches is loaded here.
        let image = |cell: Option<&StoredCell>| {
            cell.map(|cell| cell.materialize(rows.1.pages()))
                .transpose()
        };
        // Measured membership uses both projection images. Neither side's
        // visibility can be inferred from the surviving directory row.
        let scope = text(&change.key).then(|| scope_of(rows, change));
        let before = image(change.before.as_ref().map(Atom::cell))?;
        images.push((
            owners,
            change,
            before,
            image(change.after.as_ref())?,
            scope.transpose()?,
        ));
    }
    let mut watched = Vec::with_capacity(images.len());
    for (owners, change, before, after, text_scope) in &images {
        watched.push(IndexedChange {
            owners: *owners,
            key: &change.key,
            before: before.as_deref(),
            after: after.as_deref(),
            text_scope: *text_scope,
        });
    }
    // A rekey has two physical rows but one posting per entity and
    // value. Retire old keys before installing any destination keys,
    // even when the destination cluster sorts first.
    watched.sort_by_key(|change| change.after.is_some());
    indexes.apply(schema, &watched, |_| true)?;
    Ok(indexes)
}
