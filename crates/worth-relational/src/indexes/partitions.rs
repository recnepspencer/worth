//! A sparse directory of the existing index roots keyed by owner and spatial equality key.
//! A move retires the old owner's keys even when the indexed value is unchanged.
use std::collections::BTreeMap;
use worth_id::{EntityId, SchemaAspectId};
use worth_ptree::{Count, Edit, PTree};

use super::{IndexQuery, IndexSet, IndexSlot, IndexedChange};
use crate::pages::PagedTreeStore;
use crate::schema::{IndexDecl, Schema};
use crate::Error;

type Key = (u32, Option<EntityId>, Vec<u8>);
pub(super) type Partitions = PTree<Key, IndexSlot, Count, PagedTreeStore<Key, IndexSlot, Count>>;

// A pin crosses disclosure owners, never equality keys. The second root
// restricts the same predicate to one owner for settlement and ordered edits.
fn roots(
    aspect: SchemaAspectId,
    keyed: bool,
    owner: Option<EntityId>,
    fields: Option<&[worth_value::Value]>,
) -> Result<[Option<Key>; 2], Error> {
    let Some(fields) = fields else {
        return Ok([None, None]);
    };
    let key = if keyed {
        super::spatial::partition(fields)?
    } else {
        Vec::new()
    };
    Ok([
        keyed.then(|| (aspect.get(), None, key.clone())),
        owner.map(|owner| (aspect.get(), Some(owner), key)),
    ])
}

impl IndexSet {
    pub(super) fn apply_partitions(
        &mut self,
        schema: &Schema,
        changes: &[IndexedChange<'_>],
    ) -> Result<(), Error> {
        let mut groups: BTreeMap<Key, Vec<IndexedChange<'_>>> = BTreeMap::new();
        for change in changes {
            let aspect = change.key.aspect();
            let keyed = schema.aspect(aspect)?.spatial_partition().is_some();
            let [old, new] = change.owners;
            let before = roots(aspect, keyed, old, change.before)?;
            let after = roots(aspect, keyed, new, change.after)?;
            for (old, new) in before.into_iter().zip(after) {
                let same = old == new;
                if let Some(key) = old
                    && !same
                {
                    groups.entry(key).or_default().push(IndexedChange {
                        after: None,
                        ..*change
                    });
                }
                if let Some(key) = new {
                    let prior = if same { change.before } else { None };
                    groups.entry(key).or_default().push(IndexedChange {
                        before: prior,
                        ..*change
                    });
                }
            }
        }
        if groups.is_empty() {
            return Ok(());
        }
        let mut edits = Vec::with_capacity(groups.len());
        let mut roots = super::EmptySlots::default();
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
                None => Self::empty_slot(schema, &self.pages, pos, decl, &mut roots)?,
            };
            Self::feed_slot(&self.pages, schema, &group, decl, &mut slot)?;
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

    pub(crate) fn answer(
        &self,
        schema: &Schema,
        query: &IndexQuery,
        aspect: SchemaAspectId,
        owner: Option<EntityId>,
    ) -> Result<Vec<EntityId>, Error> {
        let key = query.spatial_key();
        let partition;
        let slot = if owner.is_none() && key.is_empty() {
            self.slot(schema, |d| d.aspect() == aspect && query.uses(d))?
                .ok_or(Error::Schema("probe requires its installed index"))?
        } else {
            if owner.is_some() && schema.index_owner(aspect).is_none() {
                return Err(Error::Schema("index has no owner"));
            }
            partition = self.partitions.get(&(aspect.get(), owner, key.to_vec()))?;
            let Some(slot) = partition.as_deref() else {
                return Ok(Vec::new());
            };
            slot
        };
        match (slot, query) {
            (
                IndexSlot::Spatial(index),
                IndexQuery::Spatial(query) | IndexQuery::Overlap(query, ..),
            ) => index.query(query),
            (IndexSlot::Interval(index), IndexQuery::Stab(point)) => index.stab(point),
            (IndexSlot::Multikey(index), IndexQuery::All(keys)) => index.all(keys),
            (IndexSlot::Multikey(index), IndexQuery::Any(keys)) => index.any(keys),
            (IndexSlot::Multikey(index), IndexQuery::Exact(key)) => index.exact(key),
            (IndexSlot::Multikey(index), IndexQuery::Range(lo, hi)) => index.range(lo, hi),
            _ => Err(Error::Corrupt("probe does not match its index")),
        }
    }
}
