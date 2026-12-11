//! What a tier-one producer reads through: its subject row, typed, each
//! read tracked by the spine as the exact dependency it creates, so a
//! commit re-evaluates only the outputs whose reads it touched. The output
//! is an aspect of that row and is disclosed with it, so it may derive
//! from nothing a viewer of the row might not see: a read of any other
//! row, which may live in a scope the viewer cannot read, refuses the
//! commit.

use std::collections::BTreeMap;

use worth_id::{EntityId, SchemaAspectId, TableId};
use worth_query_decl::{EntityRef, WorthEntity};
use worth_relational::{DerivedReads, Unproduced};
use worth_value::Value;

use crate::schema::EntityLayout;

/// The tracked reads of one producer evaluation.
pub struct ProducerReads<'p, 'r, 'g> {
    reads: &'p mut DerivedReads<'r, 'g>,
    layouts: &'p BTreeMap<TableId, EntityLayout>,
    producer: &'static str,
    subject: EntityId,
}

impl<'p, 'r, 'g> ProducerReads<'p, 'r, 'g> {
    pub(super) fn new(
        reads: &'p mut DerivedReads<'r, 'g>,
        layouts: &'p BTreeMap<TableId, EntityLayout>,
        (producer, subject): (&'static str, EntityId),
    ) -> Self {
        Self {
            reads,
            layouts,
            producer,
            subject,
        }
    }

    /// The layout of `id`'s entity, refused unless `id` is the subject row.
    fn layout<E: WorthEntity>(&self, id: EntityRef<E>) -> Result<&'p EntityLayout, Unproduced> {
        if id.id() != self.subject {
            return Err(Unproduced::refused(format!(
                "producer `{}` read a `{}` row other than its subject; its output is disclosed with the subject row, so it reads that row alone",
                self.producer,
                E::NAME
            )));
        }
        self.layouts.get(&E::ENTITY.table()).ok_or_else(|| {
            Unproduced::refused(format!(
                "producer `{}` read `{}`, which its `reads` does not declare",
                self.producer,
                E::NAME
            ))
        })
    }

    /// Whether the subject row `id` exists on the branch.
    pub fn exists<E: WorthEntity>(&mut self, id: EntityRef<E>) -> Result<bool, Unproduced> {
        self.layout(id)?;
        self.reads.exists(id.id())
    }

    /// The subject row `id`, or `None` when it does not exist. Every field
    /// aspect is a tracked read; no producer reading a secret field is ever
    /// registered.
    pub fn get<E: WorthEntity>(&mut self, id: EntityRef<E>) -> Result<Option<E>, Unproduced> {
        let layout = self.layout(id)?;
        if !self.reads.exists(id.id())? {
            return Ok(None);
        }
        let mut cells: BTreeMap<SchemaAspectId, Option<Vec<Value>>> = BTreeMap::new();
        for aspect in layout.field_aspects() {
            let cell = self.reads.get(id.id(), aspect)?;
            cells.insert(aspect, cell.map(|cell| cell.to_vec()));
        }
        let slots = layout
            .slots(|aspect| Ok(cells.remove(&aspect).flatten()))
            .map_err(|error| Unproduced::refused(error.to_string()))?;
        E::from_slots(&slots)
            .map(Some)
            .map_err(|error| Unproduced::refused(error.to_string()))
    }
}
