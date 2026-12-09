//! Every index a branch head keeps, one slot per declared index, each fed
//! incrementally by row changes so it is queryable on an uncommitted
//! candidate as well as on a committed head.

mod arena;
mod components;
mod inverse;
mod ordered;
mod spatial;
mod text;
mod wire;

use std::sync::Arc;

use worth_authz::ScopedCorpus;
use worth_id::{EntityId, ScopeKey};
use worth_ptree::Aabb;
use worth_value::Value;

pub use arena::Arena;
pub(crate) use components::component_of;
pub(crate) use inverse::InversePredicates;
pub(crate) use ordered::ordered_bytes;
pub(crate) use spatial::aabb_of;
pub(crate) use wire::SlotWire;

use crate::pages::Pages;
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

#[derive(Clone)]
pub(crate) struct IndexSet {
    slots: Arc<Vec<IndexSlot>>,
}

impl IndexSet {
    pub(crate) fn new(schema: &Schema, pages: &Pages) -> Result<Self, Error> {
        let slots = schema
            .indexes()
            .iter()
            .map(|decl| {
                Ok(match *decl {
                    IndexDecl::Ordered { .. } => IndexSlot::Ordered(OrderedIndex::new(pages)),
                    IndexDecl::Spatial { .. } => IndexSlot::Spatial(GridIndex::new(pages)),
                    IndexDecl::Text { aspect, field } => {
                        let policy = schema
                            .aspect(aspect)?
                            .shape()
                            .policy(field)
                            .ok_or(Error::Schema("text field"))?;
                        IndexSlot::Text(TextIndex::new(field, policy, pages)?)
                    }
                    IndexDecl::Arena { .. } => IndexSlot::Arena(DenseArena::new(pages)),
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

    /// Feeds one batch of watched row changes to every index of their
    /// aspect; each index applies its share as one batch.
    pub(crate) fn apply(
        &mut self,
        schema: &Schema,
        changes: &[IndexedChange<'_>],
    ) -> Result<(), Error> {
        if changes.is_empty() {
            return Ok(());
        }
        let slots = Arc::make_mut(&mut self.slots);
        for (decl, slot) in schema.indexes().iter().zip(slots.iter_mut()) {
            let mine = || {
                changes
                    .iter()
                    .filter(|change| change.key.aspect() == decl.aspect())
            };
            match (decl, slot) {
                (IndexDecl::Ordered { field, .. }, IndexSlot::Ordered(index)) => {
                    index.update(mine().map(|change| {
                        (
                            change.key.entity(),
                            change.before.and_then(|fields| fields.get(*field)),
                            change.after.and_then(|fields| fields.get(*field)),
                        )
                    }))?
                }
                (IndexDecl::Spatial { .. }, IndexSlot::Spatial(index)) => {
                    for change in mine() {
                        index.update(change.key.entity(), change.before, change.after)?;
                    }
                }
                (IndexDecl::Text { .. }, IndexSlot::Text(index)) => {
                    for change in mine() {
                        index.update(change.key.entity(), change.scope, change.after)?;
                    }
                }
                (IndexDecl::Arena { .. }, IndexSlot::Arena(index)) => index.update(
                    mine().map(|change| (change.key.cluster(), change.key.entity(), change.after)),
                )?,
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

    /// Entities whose `field` of `aspect` lies in `low..=high`; `None` when
    /// no ordered index covers it.
    pub(crate) fn ordered_range(
        &self,
        schema: &Schema,
        aspect: worth_id::SchemaAspectId,
        field: usize,
        low: &Value,
        high: &Value,
    ) -> Result<Option<Vec<EntityId>>, Error> {
        match self.slot(schema, |decl| *decl == IndexDecl::Ordered { aspect, field }) {
            Some(IndexSlot::Ordered(index)) => index.range(low, high).map(Some),
            _ => Ok(None),
        }
    }

    /// Entities whose `aspect` box meets `query`; `None` when no spatial
    /// index covers the aspect.
    pub(crate) fn spatial(
        &self,
        schema: &Schema,
        aspect: worth_id::SchemaAspectId,
        query: &Aabb,
    ) -> Result<Option<Vec<EntityId>>, Error> {
        match self.slot(schema, |decl| *decl == IndexDecl::Spatial { aspect }) {
            Some(IndexSlot::Spatial(index)) => index.query(query).map(Some),
            _ => Ok(None),
        }
    }

    pub(crate) fn corpus(
        &self,
        schema: &Schema,
        aspect: worth_id::SchemaAspectId,
    ) -> Result<Option<&ScopedCorpus>, Error> {
        match self.slot(
            schema,
            |decl| matches!(decl, IndexDecl::Text { aspect: a, .. } if *a == aspect),
        ) {
            Some(IndexSlot::Text(index)) => index.corpus().map(Some),
            _ => Ok(None),
        }
    }

    pub(crate) fn arena(
        &self,
        schema: &Schema,
        aspect: worth_id::SchemaAspectId,
        cluster: u64,
    ) -> Result<Option<Arc<Arena>>, Error> {
        match self.slot(schema, |decl| *decl == IndexDecl::Arena { aspect }) {
            Some(IndexSlot::Arena(index)) => index.part(cluster),
            _ => Ok(None),
        }
    }
}
