//! The delta-fed dense arena: per cluster, an aspect's `Int` fields packed
//! contiguously by entity. A commit copies only the clusters it touched,
//! once per cluster however many of its rows changed.

use std::collections::btree_map::Entry;
use std::collections::BTreeMap;
use std::sync::Arc;

use worth_id::{usize_to_u64, EntityId};
use worth_ptree::{Count, Edit, PTree};
use worth_value::Value;

use crate::pages::{Incoming, Outgoing, PageCodec, PagedTreeStore, Pages, Spilled};
use crate::Error;

/// One cluster's packed `Int` fields of one aspect: entity `i`'s fields
/// are `values()[i * width()..(i + 1) * width()]`.
#[derive(Clone, Default)]
pub struct Arena {
    width: usize,
    positions: BTreeMap<EntityId, usize>,
    entities: Vec<EntityId>,
    values: Vec<i64>,
}

impl Arena {
    fn upsert(&mut self, entity: EntityId, fields: &[Value]) {
        if self.width == 0 {
            self.width = fields.len();
        }
        let width = self.width;
        let at = *self.positions.entry(entity).or_insert_with(|| {
            self.entities.push(entity);
            self.values.resize(self.values.len() + width, 0);
            self.entities.len() - 1
        });
        // Dense: `values` holds `width` slots for every entity, so the row
        // of a held position is always present.
        let row = self.values.get_mut(at * width..(at + 1) * width);
        for (slot, field) in row.into_iter().flatten().zip(fields) {
            *slot = if let Value::Int(v) = field { *v } else { 0 };
        }
    }

    /// Swap-removes `entity`, keeping the arena dense.
    fn remove(&mut self, entity: EntityId) {
        let Some(at) = self.positions.remove(&entity) else {
            return;
        };
        let last = self.entities.len() - 1;
        let width = self.width;
        self.entities.swap_remove(at);
        // Something now sits at `at` exactly when `at` was not the last.
        if let Some(&moved) = self.entities.get(at) {
            self.values
                .copy_within(last * width..(last + 1) * width, at * width);
            self.positions.insert(moved, at);
        }
        self.values.truncate(last * width);
    }

    /// The same arena holding only the entities `keep` admits.
    pub(crate) fn retain(&self, keep: impl Fn(EntityId) -> bool) -> Self {
        let mut kept = Self {
            width: self.width,
            ..Self::default()
        };
        for (at, entity) in self.entities.iter().enumerate() {
            if keep(*entity) {
                kept.positions.insert(*entity, kept.entities.len());
                kept.entities.push(*entity);
                // Dense: every held entity has its full row.
                let row = self.values.get(at * self.width..(at + 1) * self.width);
                kept.values.extend_from_slice(row.unwrap_or_default());
            }
        }
        kept
    }

    pub fn entities(&self) -> &[EntityId] {
        &self.entities
    }

    pub fn values(&self) -> &[i64] {
        &self.values
    }

    pub fn width(&self) -> usize {
        self.width
    }
}

impl PageCodec for Arena {
    type Wire = (u64, (Vec<EntityId>, Vec<i64>));

    fn wire(&self, _: &mut Outgoing<'_>) -> Result<Self::Wire, Error> {
        Ok((
            usize_to_u64(self.width),
            (self.entities.clone(), self.values.clone()),
        ))
    }

    fn unwire(
        (width, (entities, values)): Self::Wire,
        _: &mut Incoming<'_>,
    ) -> Result<Self, Error> {
        let width = usize::try_from(width).map_err(|_| Error::Corrupt("arena width"))?;
        if entities.len().checked_mul(width) != Some(values.len()) {
            return Err(Error::Corrupt("arena shape"));
        }
        let positions: BTreeMap<EntityId, usize> = entities
            .iter()
            .enumerate()
            .map(|(at, entity)| (*entity, at))
            .collect();
        if positions.len() != entities.len() {
            return Err(Error::Corrupt("arena entities repeat"));
        }
        Ok(Self {
            width,
            positions,
            entities,
            values,
        })
    }
}

pub(super) type ArenaTree =
    PTree<u64, Spilled<Arena>, Count, PagedTreeStore<u64, Spilled<Arena>, Count>>;

#[derive(Clone)]
pub(super) struct DenseArena(pub(super) ArenaTree);

impl DenseArena {
    pub(super) fn new(pages: &Pages) -> Self {
        Self(PTree::new(PagedTreeStore::over(pages)))
    }

    /// Applies one batch of `(cluster, entity, fields)` changes, copying
    /// each touched cluster's arena once and installing them in one descent.
    pub(super) fn update<'a>(
        &mut self,
        changes: impl IntoIterator<Item = (u64, EntityId, Option<&'a [Value]>)>,
    ) -> Result<(), Error> {
        let mut touched: BTreeMap<u64, Arena> = BTreeMap::new();
        for (cluster, entity, after) in changes {
            let part = match touched.entry(cluster) {
                Entry::Occupied(part) => part.into_mut(),
                Entry::Vacant(slot) => {
                    let part = self.part(cluster)?;
                    slot.insert(part.map(|part| (*part).clone()).unwrap_or_default())
                }
            };
            match after {
                Some(fields) => part.upsert(entity, fields),
                None => part.remove(entity),
            }
        }
        self.0 = self.0.edit_batch(
            touched
                .into_iter()
                .map(|(cluster, part)| Edit::Put(cluster, Spilled::new(part))),
        )?;
        Ok(())
    }

    pub(super) fn part(&self, cluster: u64) -> Result<Option<Arc<Arena>>, Error> {
        let Some(part) = self.0.get(&cluster)? else {
            return Ok(None);
        };
        Ok(Some(part.load()?))
    }
}
