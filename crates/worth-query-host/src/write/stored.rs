//! The stored row a write starts from: its owner, and its slots as stored,
//! a cold spilled field left unread so no write beside it reads its blob.

use worth_id::EntityId;
use worth_value::Value;

use crate::Error;
use worth_query_settle::{EntityLayout, Written};

impl crate::write::EditStageCore<'_> {
    pub(super) fn parent_of(
        &mut self,
        layout: &EntityLayout,
        entity: EntityId,
    ) -> Result<Option<EntityId>, Error> {
        let Some(owner) = layout.owner() else {
            return Ok(None);
        };
        Ok(match self.tx.get(entity, owner.aspect())?.as_deref() {
            Some([Value::Entity(parent)]) => Some(*parent),
            _ => None,
        })
    }

    /// Writes one slot of `entity`, keeping the others as stored.
    pub(super) fn set_slot(
        &mut self,
        layout: &EntityLayout,
        (entity, field): (EntityId, usize),
        value: Option<Value>,
    ) -> Result<(), Error> {
        self.visible(entity)?;
        self.write_slot(layout, (entity, field), value, Written::one(layout, field)?)
    }

    pub(super) fn write_slot(
        &mut self,
        layout: &EntityLayout,
        (entity, field): (EntityId, usize),
        value: Option<Value>,
        written: Written,
    ) -> Result<(), Error> {
        let (before, cold) = self.stored_slots(layout, entity)?;
        let mut after = before.clone();
        let Some(slot) = after.get_mut(field) else {
            return Err(Error::unsupported(
                layout.name(),
                "a row has one slot per declared field",
            ));
        };
        *slot = value;
        let parent = self.parent_of(layout, entity)?;
        self.store(
            (layout, entity),
            ((&before, parent), &cold),
            (&after, parent),
            written,
        )
    }

    /// The stored slots of `entity`, and the fields left unread: a spilled
    /// one not in memory is `None`, so no write beside it reads its blob,
    /// refused or not. A cold formula source is read only by an admission
    /// that names it.
    pub(super) fn stored_slots(
        &mut self,
        layout: &EntityLayout,
        entity: EntityId,
    ) -> Result<(Vec<Option<Value>>, Vec<usize>), Error> {
        let (tx, mut cold) = (&mut self.tx, Vec::new());
        let mut slots = layout.slots(|aspect| {
            if tx.cold(entity, aspect)? {
                cold.extend(layout.field_of(aspect));
                return Ok(None);
            }
            Ok(tx.get(entity, aspect)?)
        })?;
        for &index in &cold {
            if let Some(slot) = slots.get_mut(index) {
                *slot = None;
            }
        }
        Ok((slots, cold))
    }
}
