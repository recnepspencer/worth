//! A sparse directory of the existing index roots keyed by owner.
//! A move retires the old owner's keys even when the indexed value is unchanged.
use std::collections::BTreeMap;
use worth_id::EntityId;
use worth_ptree::{Count, Edit, PTree};

use super::{IndexQuery, IndexSet, IndexSlot, IndexedChange};
use crate::pages::PagedTreeStore;
use crate::regions::Lane;
use crate::schema::{IndexDecl, Schema};
use crate::Error;

type Key = (u32, EntityId);
pub(super) type Partitions = PTree<Key, IndexSlot, Count, PagedTreeStore<Key, IndexSlot, Count>>;

impl IndexedChange<'_> {
    /// Split a move once at each directory boundary. Within a root keep the
    /// before and after together so an unchanged posting stays untouched.
    pub(super) fn group<K: Ord>(
        mut self,
        groups: &mut BTreeMap<K, Vec<Self>>,
        before: Option<K>,
        after: Option<K>,
    ) {
        if before != after {
            if let Some(key) = before {
                let retired = Self {
                    after: None,
                    ..self
                };
                groups.entry(key).or_default().push(retired);
            }
            self.before = None;
        }
        if let Some(key) = after {
            groups.entry(key).or_default().push(self);
        }
    }
}

impl IndexSet {
    pub(super) fn apply_partitions(
        &mut self,
        schema: &Schema,
        changes: &[IndexedChange<'_>],
    ) -> Result<(), Error> {
        let mut groups = BTreeMap::new();
        for change in changes {
            let [old, new] = change
                .owners
                .map(|owner| owner.map(|id| (change.key.aspect().get(), id)));
            change.group(&mut groups, old, new);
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
                IndexSlot::Grids(grids) => grids.is_empty(),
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

    /// The one slot that answers `lane`, so a region always names what was
    /// read.
    pub(super) fn scoped_slot(
        &self,
        schema: &Schema,
        lane: Lane,
        accepts: impl Fn(&IndexDecl) -> bool,
    ) -> Result<Option<IndexSlot>, Error> {
        match lane {
            Lane::Owner(aspect, owner) => {
                if schema.index_owner(aspect).is_none() {
                    return Err(Error::Schema("index has no owner"));
                }
                let slot = self.partitions.get(&(aspect.get(), owner))?;
                Ok(slot.map(|s| s.clone()))
            }
            Lane::Global(aspect) => {
                let slot = self.slot(schema, |d| d.aspect() == aspect && accepts(d))?;
                let slot = slot.ok_or(Error::Schema("probe requires its installed index"))?;
                Ok(Some(slot.clone()))
            }
        }
    }

    pub(crate) fn answer(
        &self,
        schema: &Schema,
        query: &IndexQuery,
        lane: Lane,
    ) -> Result<Vec<EntityId>, Error> {
        let key = query.spatial_key();
        let index = schema.aspect(lane.aspect())?;
        if index.spatial_partition().is_some() == key.is_empty() {
            return Err(Error::Schema("wrong spatial partition"));
        }
        if let IndexQuery::Spatial(area) | IndexQuery::Overlap(area, ..) = query {
            super::check_encoding(index, area)?;
        }
        let Some(slot) = self.scoped_slot(schema, lane, |d| query.uses(d))? else {
            return Ok(Vec::new());
        };
        match (slot, query) {
            (
                IndexSlot::Spatial(index),
                IndexQuery::Spatial(query) | IndexQuery::Overlap(query, ..),
            ) => index.query(query),
            (IndexSlot::Grids(grids), IndexQuery::Overlap(area, _, key)) => grids
                .get(key)?
                .map_or_else(|| Ok(Vec::new()), |grid| grid.query(area)),
            (IndexSlot::Interval(index), IndexQuery::Stab(point)) => index.stab(point),
            (IndexSlot::Multikey(index), IndexQuery::All(keys)) => index.all(keys),
            (IndexSlot::Multikey(index), IndexQuery::Any(keys)) => index.any(keys),
            (IndexSlot::Multikey(index), IndexQuery::Exact(key)) => index.exact(key),
            (IndexSlot::Multikey(index), IndexQuery::Range(lo, hi)) => index.range(lo, hi),
            _ => Err(Error::Corrupt("probe does not match its index")),
        }
    }
}
