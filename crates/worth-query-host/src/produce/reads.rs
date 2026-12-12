//! What a tier-one producer reads through: single fields, typed, each read
//! tracked by the spine as the exact `(row, field aspect)` dependency it
//! creates, so a commit re-evaluates only the outputs whose reads it
//! touched. The output is an aspect of the subject row and is disclosed
//! with it, so it may derive only from what every viewer of the subject
//! sees: the subject's own fields and those of rows disclosed with the
//! same owner (`#[worth(disclosed_with = ...)]`), of entities its
//! `reads(...)` declares. A read of another row of an entity in no
//! co-disclosure class refuses the commit; the spine reads a class row of
//! another owner as absent, which a required field refuses.

use std::collections::BTreeMap;

use worth_id::{EntityId, TableId};
use worth_query_decl::{EntityRef, FieldRef, FieldType, WorthEntity};
use worth_relational::{DerivedReads, Unproduced};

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

    /// The layout of `id`'s entity, refused unless the producer's `reads`
    /// declares it and `id` is the subject or its entity is in a class.
    fn layout<E: WorthEntity>(&self, id: EntityRef<E>) -> Result<&'p EntityLayout, Unproduced> {
        let layout = self.layouts.get(&E::ENTITY.table()).ok_or_else(|| {
            Unproduced::refused(format!(
                "producer `{}` read `{}`, which its `reads` does not declare",
                self.producer,
                E::ROW_NAME
            ))
        })?;
        if id.id() != self.subject && layout.class.is_none() {
            return Err(Unproduced::refused(format!(
                "producer `{}` read a `{}` row other than its subject; its output is disclosed with the subject row, so it reads only rows disclosed with it",
                self.producer,
                E::ROW_NAME
            )));
        }
        Ok(layout)
    }

    /// Whether row `id` exists on the branch: the subject, or a row
    /// disclosed with the subject's owner.
    pub fn exists<E: WorthEntity>(&mut self, id: EntityRef<E>) -> Result<bool, Unproduced> {
        self.layout(id)?;
        self.reads.exists(id.id())
    }

    /// Field `field` of row `id`: one tracked read of that field's aspect
    /// alone, so an edit of any other field never re-evaluates the output.
    /// A row that does not exist reads as absent, which a required field
    /// refuses.
    pub fn field<E: WorthEntity, T: FieldType, const I: u16>(
        &mut self,
        id: EntityRef<E>,
        field: FieldRef<E, T, I>,
    ) -> Result<T, Unproduced> {
        let layout = self.layout(id)?;
        let slot = layout.slots.get(field.index()).ok_or_else(|| {
            Unproduced::refused(format!("`{}` has no field {}", E::ROW_NAME, field.name()))
        })?;
        let cell = self.reads.get(id.id(), slot.aspect)?;
        let value = match cell {
            Some(cell) => slot.value(&cell).map_err(refusal)?,
            None => slot.value(&[]).map_err(refusal)?,
        };
        T::read_slot(value.as_ref(), field.name()).map_err(refusal)
    }
}

fn refusal(error: impl std::fmt::Display) -> Unproduced {
    Unproduced::refused(error.to_string())
}
