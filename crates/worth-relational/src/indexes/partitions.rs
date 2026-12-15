//! A sparse directory of the existing index roots keyed by owner.
//! A move retires the old owner's keys even when the indexed value is unchanged.
use std::collections::BTreeMap;
use worth_id::{EntityId, SchemaAspectId};
use worth_ptree::{Count, Edit, PTree};

use super::{IndexQuery, IndexSet, IndexSlot, IndexedChange};
use crate::pages::PagedTreeStore;
use crate::schema::{IndexDecl, Schema};
use crate::Error;

type Key = (u32, EntityId);
pub(super) type Partitions = PTree<Key, IndexSlot, Count, PagedTreeStore<Key, IndexSlot, Count>>;

impl IndexSet {
    pub(super) fn apply_partitions(
        &mut self,
        schema: &Schema,
        changes: &[IndexedChange<'_>],
        staged: &crate::schema::Staged,
    ) -> Result<(), Error> {
        let mut groups: BTreeMap<Key, Vec<IndexedChange<'_>>> = BTreeMap::new();
        for change in changes {
            let [before, after] = change.owners;
            let id = change.key.aspect().get();
            if let Some(owner) = before
                && Some(owner) != after
            {
                groups.entry((id, owner)).or_default().push(IndexedChange {
                    after: None,
                    ..*change
                });
            }
            if let Some(owner) = after {
                let prior = if before == after { change.before } else { None };
                groups.entry((id, owner)).or_default().push(IndexedChange {
                    before: prior,
                    ..*change
                });
            }
        }
        if groups.is_empty() {
            return Ok(());
        }
        let mut edits = Vec::with_capacity(groups.len());
        for (key, group) in groups {
            let (pos, decl) = schema
                .indexes()
                .iter()
                .enumerate()
                .filter(|(_, decl)| decl.aspect().get() == key.0 && decl.probeable())
                // An extracted field can also lead an ordered query. Only
                // postings use that field's partition in this case.
                .min_by_key(|(_, decl)| matches!(decl, IndexDecl::Ordered { .. }))
                .ok_or(Error::Schema("missing partitioned index"))?;
            let mut slot = match self.partitions.get(&key)? {
                Some(root) => (*root).clone(),
                None => Self::empty_slot(schema, &self.pages, pos, decl)?,
            };
            let blobs = crate::schema::Blobs::stored(&self.pages).staged(staged);
            Self::feed_slot(blobs, schema, &group, decl, &mut slot)?;
            let empty = match &slot {
                IndexSlot::Spatial(idx) => idx.0.is_empty(),
                IndexSlot::Interval(idx) => idx.0.tree().is_empty(),
                IndexSlot::Multikey(idx) => idx.entities.is_empty(),
                IndexSlot::Ordered(index) => index.0.is_empty(),
                IndexSlot::Arena(_) | IndexSlot::GroupSum(_) | IndexSlot::Text(_) => {
                    return Err(Error::Schema("unexpected partition type"))
                }
            };
            edits.push(if empty {
                Edit::Remove(key)
            } else {
                Edit::Put(key, slot)
            });
        }
        self.partitions = self.partitions.edit_batch(edits)?;
        Ok(())
    }

    pub(super) fn owned(
        &self,
        schema: &Schema,
        aspect: SchemaAspectId,
        owner: EntityId,
        probe: &IndexQuery,
    ) -> Result<Vec<EntityId>, Error> {
        if schema.index_owner(aspect).is_none() {
            return Err(Error::Schema("index has no owner"));
        }
        let Some(slot) = self.partitions.get(&(aspect.get(), owner))? else {
            return Ok(Vec::new());
        };
        match (&*slot, probe) {
            (
                IndexSlot::Spatial(index),
                IndexQuery::Spatial(query) | IndexQuery::Overlap(query, _),
            ) => index.query(query),
            (IndexSlot::Interval(index), IndexQuery::Stab(point)) => index.stab(point),
            (IndexSlot::Multikey(index), IndexQuery::All(keys)) => index.all(keys),
            (IndexSlot::Multikey(index), IndexQuery::Any(keys)) => index.any(keys),
            (IndexSlot::Multikey(index), IndexQuery::Exact(key)) => index.exact(key),
            (IndexSlot::Multikey(index), IndexQuery::Range(lo, hi)) => index.range(lo, hi),
            _ => Err(Error::Corrupt("owner partition does not match its index")),
        }
    }
}
