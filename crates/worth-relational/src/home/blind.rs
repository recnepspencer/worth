//! The rows of a merge its principal may not read. A manual field's
//! condition reads the field's base, target and source values; on a row
//! the merging principal may not read at its placement on the target or
//! the source, the condition is never evaluated and the change escalates,
//! so neither a conflict, a landing nor a gate verdict ever turns on a
//! value the principal may not see (S8).

use std::collections::BTreeSet;
use std::sync::Arc;

use worth_id::{BranchId, EntityId};

use super::Home;
use crate::commit::DbRoot;
use crate::rows::{
    directory_key, ClusterSpec, DirectoryRow, Draft, RowKey, RowSpace, Scope, RESERVED_CLUSTERS,
};
use crate::view::{ReadView, Reader};
use crate::Error;

impl Home {
    /// The audience's views of `target` and `source` on `root`.
    pub(super) fn views_of(
        &self,
        root: &Arc<DbRoot>,
        (target, source): (BranchId, BranchId),
        reader: Reader,
    ) -> Result<(ReadView, ReadView), Error> {
        let now = self.now()?;
        let view = |branch| {
            let audience = reader.on(branch, now);
            ReadView::at(self.shared.schema.clone(), root.clone(), audience, None)
        };
        Ok((view(target)?, view(source)?))
    }

    /// Every key of `keys` the audience of `views` reads: each entity the
    /// key belongs to (both ends of an edge) readable where it stands on
    /// the target head (`rows.0`) and on the source (`rows.1`).
    pub(super) fn visible_keys(
        &self,
        (into, from): &(ReadView, ReadView),
        rows: (&RowSpace, &RowSpace),
        keys: &BTreeSet<RowKey>,
    ) -> Result<BTreeSet<RowKey>, Error> {
        let mut visible = BTreeSet::new();
        'keys: for key in keys {
            for entity in ClusterSpec::of(key)?
                .endpoints
                .of(key)
                .into_iter()
                .flatten()
            {
                if !(readable(into, rows.0, entity)? && readable(from, rows.1, entity)?) {
                    continue 'keys;
                }
            }
            visible.insert(*key);
        }
        Ok(visible)
    }

    /// Every key of `keys` on an aspect with manual fields whose entity the
    /// audience of `views` may not read where it stands on the target head
    /// (`rows.0`) or the source (`rows.1`).
    pub(super) fn blind_keys(
        &self,
        (into, from): &(ReadView, ReadView),
        rows: (&RowSpace, &RowSpace),
        keys: &BTreeSet<RowKey>,
    ) -> Result<BTreeSet<RowKey>, Error> {
        let schema = &self.shared.schema;
        let mut blind = BTreeSet::new();
        for key in keys {
            let manual = key.scope() == Scope::Branch
                && key.cluster() < RESERVED_CLUSTERS
                && schema
                    .aspect(key.aspect())
                    .is_ok_and(|decl| !decl.manual_fields().is_empty());
            if !manual {
                continue;
            }
            let entity = key.entity();
            if !(readable(into, rows.0, entity)? && readable(from, rows.1, entity)?) {
                blind.insert(*key);
            }
        }
        Ok(blind)
    }
}

/// Whether `view`'s audience reads `entity` where it stands on `rows`; an
/// entity absent there has nothing to read.
pub(super) fn readable(view: &ReadView, rows: &RowSpace, entity: EntityId) -> Result<bool, Error> {
    match rows.get(&directory_key(entity))? {
        None => Ok(true),
        Some(row) => view.may_see(entity, DirectoryRow::decode(row.cell())?.scope),
    }
}

/// [`readable`] over a draft's current rows.
pub(super) fn readable_in(view: &ReadView, draft: &Draft, entity: EntityId) -> Result<bool, Error> {
    match draft.peek(&directory_key(entity))? {
        None => Ok(true),
        Some(cell) => view.may_see(entity, DirectoryRow::decode(&cell)?.scope),
    }
}
