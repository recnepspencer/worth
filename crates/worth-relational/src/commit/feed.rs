//! Feeding committed row changes to a head's indexes.

use std::sync::Arc;

use worth_id::{EntityId, SchemaAspectId, ScopeKey};
use worth_value::Value;

use crate::indexes::{IndexSet, IndexedChange};
use crate::pages::Pages;
use crate::rows::{directory_key, Atom, DirectoryRow, RowChange, RowKey, RowSpace, StoredCell};
use crate::schema::{IndexDecl, Schema};
use crate::Error;

/// One materialized before/after change ready to feed into an [`IndexSet`].
pub(super) struct MaterializedChange {
    pub(super) key: RowKey,
    pub(super) deadlines: [Option<i64>; 2],
    pub(super) owners: [Option<EntityId>; 2],
    pub(super) before: Option<Arc<[Value]>>,
    pub(super) after: Option<Arc<[Value]>>,
    pub(super) text_scope: Option<ScopeKey>,
}

impl MaterializedChange {
    pub(super) fn as_indexed(&self) -> IndexedChange<'_> {
        IndexedChange {
            owners: self.owners,
            deadlines: self.deadlines,
            key: &self.key,
            before: self.before.as_deref(),
            after: self.after.as_deref(),
            text_scope: self.text_scope,
        }
    }
}

/// Shared before/after index-change builder used by both commit index feeding
/// (`feed_indexes_matching`) and ordered-prefix advancement (`advance_prefix`).
#[derive(Default)]
pub(super) struct IndexChanges {
    entries: Vec<MaterializedChange>,
}

impl IndexChanges {
    pub(super) fn push(&mut self, entry: MaterializedChange) {
        self.entries.push(entry);
    }

    pub(super) fn push_cells(
        &mut self,
        pages: &Pages,
        key: RowKey,
        owners: [Option<EntityId>; 2],
        deadlines: [Option<i64>; 2],
        (before, after): (Option<&StoredCell>, Option<&StoredCell>),
        text_scope: Option<ScopeKey>,
    ) -> Result<(), Error> {
        self.push(MaterializedChange {
            key,
            owners,
            deadlines,
            before: materialize_opt(pages, before)?,
            after: materialize_opt(pages, after)?,
            text_scope,
        });
        Ok(())
    }

    /// Retires old keys before installing destination keys, then applies all
    /// accumulated changes to `indexes` for declarations matching `include`.
    pub(super) fn apply(
        &self,
        indexes: &mut IndexSet,
        schema: &Schema,
        include: impl Fn(&IndexDecl) -> bool,
    ) -> Result<(), Error> {
        let mut watched: Vec<_> = self
            .entries
            .iter()
            .map(MaterializedChange::as_indexed)
            .collect();
        indexes.apply(schema, &mut watched, include)
    }
}

pub(super) fn materialize_opt(
    pages: &Pages,
    cell: Option<&StoredCell>,
) -> Result<Option<Arc<[Value]>>, Error> {
    cell.map(|c| c.materialize(pages)).transpose()
}

pub(super) fn deadline(cell: &StoredCell) -> Option<i64> {
    match cell.field(0) {
        Some(Value::Timestamp(end)) => Some(end.unix_micros()),
        _ => None,
    }
}

pub(super) fn aspect_at(key: RowKey, aspect: SchemaAspectId) -> RowKey {
    RowKey::new(key.scope(), key.cluster(), key.entity(), aspect)
}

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
    indexes: IndexSet,
    rows: (&RowSpace, &RowSpace),
    changes: &[RowChange],
) -> Result<IndexSet, Error> {
    feed_indexes_matching(schema, indexes, rows, changes, |_| true)
}

/// Applies only indexes satisfying `include`, letting settlement-preserved
/// probeable indexes skip redundant re-indexing.
pub(crate) fn feed_indexes_matching(
    schema: &Schema,
    mut indexes: IndexSet,
    rows: (&RowSpace, &RowSpace),
    changes: &[RowChange],
    include: impl Fn(&IndexDecl) -> bool,
) -> Result<IndexSet, Error> {
    if changes.is_empty() || !schema.indexes().iter().any(&include) {
        return Ok(indexes);
    }
    let mut batch = IndexChanges::default();
    let text = |key: &RowKey| {
        schema
            .index_slots(key.aspect())
            .any(|(_, decl)| matches!(decl, IndexDecl::Text { .. }))
    };
    let mut moved = crate::rows::scope_updates(rows.0, changes, text)?;
    // Reparenting changes a partition even if the index key itself is unchanged.
    let mut keys: std::collections::BTreeSet<_> =
        changes.iter().chain(&moved).map(|c| c.key).collect();
    for change in changes.iter().filter(|c| c.key.bundled()) {
        let source = change.key.aspect();
        let owners = schema
            .owned_indexes(source)
            .iter()
            .filter(|_| change.before.is_some() && change.after.is_some());
        for &aspect in owners.chain(schema.timed_groups(source)) {
            let key = aspect_at(change.key, aspect);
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
            let key = aspect_at(change.key, owner);
            for (at, space) in owners.iter_mut().zip([rows.0, rows.1]) {
                *at = space
                    .get(&key)?
                    .and_then(|atom| crate::rows::named(atom.cell()));
            }
        }
        // Measured membership uses both projection images. Neither side's
        // visibility can be inferred from the surviving directory row.
        let scope = text(&change.key)
            .then(|| scope_of(rows, change))
            .transpose()?;
        let mut deadlines = [None; 2];
        if schema.measured(change.key.aspect())
            && let Some(&aspect) = schema.deadlines().get(&change.key.entity().table())
        {
            let key = aspect_at(change.key, aspect);
            for (end, space) in deadlines.iter_mut().zip([rows.0, rows.1]) {
                *end = space.get(&key)?.and_then(|atom| deadline(atom.cell()));
            }
        }
        batch.push_cells(
            rows.1.pages(),
            change.key,
            owners,
            deadlines,
            (
                change.before.as_ref().map(Atom::cell),
                change.after.as_ref(),
            ),
            scope,
        )?;
    }
    batch.apply(&mut indexes, schema, include)?;
    Ok(indexes)
}

/// Merges settlement-preserved probeable indexes with any post-settlement
/// edits and any non-probeable indexes.
pub(crate) fn finish_candidate_indexes(
    schema: &Schema,
    base_indexes: &IndexSet,
    base_rows: &RowSpace,
    rows: &RowSpace,
    changes: &[RowChange],
    settled: Option<(Arc<Vec<RowChange>>, RowSpace, IndexSet)>,
) -> Result<IndexSet, Error> {
    let Some((applied, applied_rows, mut indexes)) = settled else {
        return feed_indexes(schema, base_indexes.clone(), (base_rows, rows), changes);
    };
    if !std::ptr::eq(applied.as_slice(), changes) && applied.as_slice() != changes {
        let mut prior = std::collections::BTreeMap::new();
        for change in applied.iter() {
            prior.insert(change.key, change.after.as_ref());
        }
        let mut post = Vec::new();
        for change in changes {
            if prior.get(&change.key).copied().flatten() != change.after.as_ref() {
                post.push(RowChange {
                    key: change.key,
                    before: applied_rows.get(&change.key)?,
                    after: change.after.clone(),
                    phase: change.phase,
                });
            }
        }
        indexes = feed_indexes_matching(
            schema,
            indexes,
            (&applied_rows, rows),
            &post,
            IndexDecl::probeable,
        )?;
    }
    feed_indexes_matching(schema, indexes, (base_rows, rows), changes, |decl| {
        !decl.probeable()
    })
}
