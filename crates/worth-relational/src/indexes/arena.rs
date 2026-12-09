//! The delta-fed dense arena: per cluster, an aspect's `Int` fields packed
//! contiguously by entity. A commit copies only the clusters it touched.

use std::collections::BTreeMap;
use std::sync::Arc;

use worth_id::EntityId;
use worth_value::Value;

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
        for (slot, field) in self.values[at * width..(at + 1) * width]
            .iter_mut()
            .zip(fields)
        {
            *slot = match field {
                Value::Int(v) => *v,
                _ => 0,
            };
        }
    }

    /// Swap-removes `entity`, keeping the arena dense.
    fn remove(&mut self, entity: EntityId) {
        let Some(at) = self.positions.remove(&entity) else {
            return;
        };
        let last = self.entities.len() - 1;
        let width = self.width;
        if at != last {
            let moved = self.entities[last];
            self.entities[at] = moved;
            self.values
                .copy_within(last * width..(last + 1) * width, at * width);
            self.positions.insert(moved, at);
        }
        self.entities.pop();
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
                kept.values
                    .extend_from_slice(&self.values[at * self.width..(at + 1) * self.width]);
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

#[derive(Clone, Default)]
pub(super) struct DenseArena {
    parts: BTreeMap<u64, Arc<Arena>>,
}

impl DenseArena {
    pub(super) fn update(&mut self, cluster: u64, entity: EntityId, after: Option<&[Value]>) {
        let part = Arc::make_mut(self.parts.entry(cluster).or_default());
        match after {
            Some(fields) => part.upsert(entity, fields),
            None => part.remove(entity),
        }
    }

    pub(super) fn part(&self, cluster: u64) -> Option<Arc<Arena>> {
        self.parts.get(&cluster).cloned()
    }
}
