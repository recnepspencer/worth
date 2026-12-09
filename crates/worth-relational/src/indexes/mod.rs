//! Every index a branch head keeps, one slot per declared index, each fed
//! incrementally by row changes so it is queryable on an uncommitted
//! candidate as well as on a committed head.

mod arena;
mod components;
mod inverse;
mod ordered;
mod spatial;
mod text;

use std::sync::Arc;

use worth_authz::ScopedCorpus;
use worth_id::{EntityId, ScopeKey};
use worth_ptree::Aabb;
use worth_value::Value;

pub use arena::Arena;
pub(crate) use components::component_of;
pub(crate) use inverse::InversePredicates;

use crate::rows::{RowKey, Scope, RESERVED_CLUSTERS};
use crate::schema::{IndexDecl, Schema};
use crate::Error;
use arena::DenseArena;
use ordered::OrderedIndex;
use spatial::GridIndex;
use text::TextIndex;

#[derive(Clone)]
enum IndexSlot {
    Ordered(OrderedIndex),
    Spatial(GridIndex),
    Text(TextIndex),
    Arena(DenseArena),
}

/// One row change as an index sees it.
pub(crate) struct IndexedChange<'a> {
    pub(crate) key: &'a RowKey,
    pub(crate) before: Option<&'a [Value]>,
    pub(crate) after: Option<&'a [Value]>,
    /// The disclosure scope of the changed entity.
    pub(crate) scope: ScopeKey,
}

#[derive(Clone, Default)]
pub(crate) struct IndexSet {
    slots: Arc<Vec<IndexSlot>>,
}

impl IndexSet {
    pub(crate) fn new(schema: &Schema) -> Result<Self, Error> {
        let slots = schema
            .indexes()
            .iter()
            .map(|decl| {
                Ok(match *decl {
                    IndexDecl::Ordered { .. } => IndexSlot::Ordered(OrderedIndex::default()),
                    IndexDecl::Spatial { .. } => IndexSlot::Spatial(GridIndex::default()),
                    IndexDecl::Text { aspect, field } => {
                        let policy = schema
                            .aspect(aspect)?
                            .shape()
                            .policy(field)
                            .ok_or(Error::Schema("text field"))?;
                        IndexSlot::Text(TextIndex::new(field, policy)?)
                    }
                    IndexDecl::Arena { .. } => IndexSlot::Arena(DenseArena::default()),
                })
            })
            .collect::<Result<_, Error>>()?;
        Ok(Self {
            slots: Arc::new(slots),
        })
    }

    /// Whether any declared index reads rows of `key`.
    pub(crate) fn watches(schema: &Schema, key: &RowKey) -> bool {
        key.scope() == Scope::Branch
            && key.cluster() < RESERVED_CLUSTERS
            && schema
                .indexes()
                .iter()
                .any(|decl| decl.aspect() == key.aspect())
    }

    pub(crate) fn apply(
        &mut self,
        schema: &Schema,
        change: &IndexedChange<'_>,
    ) -> Result<(), Error> {
        if !Self::watches(schema, change.key) {
            return Ok(());
        }
        let entity = change.key.entity();
        let slots = Arc::make_mut(&mut self.slots);
        for (decl, slot) in schema.indexes().iter().zip(slots.iter_mut()) {
            if decl.aspect() != change.key.aspect() {
                continue;
            }
            match (decl, slot) {
                (IndexDecl::Ordered { field, .. }, IndexSlot::Ordered(index)) => index.update(
                    entity,
                    change.before.and_then(|fields| fields.get(*field)),
                    change.after.and_then(|fields| fields.get(*field)),
                ),
                (IndexDecl::Spatial { .. }, IndexSlot::Spatial(index)) => {
                    index.update(entity, change.before, change.after)?
                }
                (IndexDecl::Text { .. }, IndexSlot::Text(index)) => {
                    index.update(entity, change.scope, change.after)
                }
                (IndexDecl::Arena { .. }, IndexSlot::Arena(index)) => {
                    index.update(change.key.cluster(), entity, change.after)
                }
                _ => return Err(Error::Schema("index slot does not match its declaration")),
            }
        }
        Ok(())
    }

    fn slot(&self, schema: &Schema, wanted: impl Fn(&IndexDecl) -> bool) -> Option<&IndexSlot> {
        schema
            .indexes()
            .iter()
            .position(wanted)
            .and_then(|at| self.slots.get(at))
    }

    pub(crate) fn ordered_range(
        &self,
        schema: &Schema,
        aspect: worth_id::SchemaAspectId,
        field: usize,
        low: &Value,
        high: &Value,
    ) -> Vec<EntityId> {
        match self.slot(schema, |decl| *decl == IndexDecl::Ordered { aspect, field }) {
            Some(IndexSlot::Ordered(index)) => index.range(low, high),
            _ => Vec::new(),
        }
    }

    pub(crate) fn spatial(
        &self,
        schema: &Schema,
        aspect: worth_id::SchemaAspectId,
        query: &Aabb,
    ) -> Vec<EntityId> {
        match self.slot(schema, |decl| *decl == IndexDecl::Spatial { aspect }) {
            Some(IndexSlot::Spatial(index)) => index.query(query),
            _ => Vec::new(),
        }
    }

    pub(crate) fn corpus(
        &self,
        schema: &Schema,
        aspect: worth_id::SchemaAspectId,
    ) -> Option<&ScopedCorpus> {
        match self.slot(
            schema,
            |decl| matches!(decl, IndexDecl::Text { aspect: a, .. } if *a == aspect),
        ) {
            Some(IndexSlot::Text(index)) => Some(index.corpus()),
            _ => None,
        }
    }

    pub(crate) fn arena(
        &self,
        schema: &Schema,
        aspect: worth_id::SchemaAspectId,
        cluster: u64,
    ) -> Option<Arc<Arena>> {
        match self.slot(schema, |decl| *decl == IndexDecl::Arena { aspect }) {
            Some(IndexSlot::Arena(index)) => index.part(cluster),
            _ => None,
        }
    }
}
