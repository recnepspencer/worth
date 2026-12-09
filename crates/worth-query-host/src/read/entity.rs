//! One entity row as the reader observes it, decoded field by field
//! against the program's declaration.

use std::marker::PhantomData;

use worth_authz::{DisclosedField, DisclosedRow};
use worth_id::EntityId;
use worth_query_decl::{EntityRef, FieldRef, FieldType, WorthEntity, WorthRow};
use worth_relational::ReadView;
use worth_value::Value;

use crate::schema::{holds, EntityLayout};
use crate::Error;

/// The declared fields of one row: `None` where an optional field is
/// absent, otherwise the field as disclosed.
pub(crate) type Slots = Vec<Option<DisclosedField>>;

/// The fields of `entity` as `view` discloses them, or `None` when the
/// entity is absent or invisible: the two are never told apart.
pub(crate) fn disclose_row(
    view: &ReadView,
    layout: &EntityLayout,
    entity: EntityId,
) -> Result<Option<(DisclosedRow, Slots)>, Error> {
    let Some(row) = view.get(entity, layout.row)? else {
        return Ok(None);
    };
    let slots = slots_of(view, layout, &row)?;
    Ok(Some((row, slots)))
}

/// The declared fields of a disclosed row aspect, with every counter read
/// from its own aspect.
pub(crate) fn slots_of(
    view: &ReadView,
    layout: &EntityLayout,
    row: &DisclosedRow,
) -> Result<Slots, Error> {
    let entity = row.row().entity();
    let mut slots = Vec::with_capacity(layout.fields.len());
    for (index, field) in layout.fields.iter().enumerate() {
        let slot = match (layout.side_of(index), row.field(index)) {
            (Some(aspect), _) => view
                .get(entity, aspect)?
                .and_then(|total| total.field(0).cloned()),
            (None, Some(DisclosedField::Value(value))) if !holds(field.shape().kind(), value) => {
                None
            }
            (None, other) => other.cloned(),
        };
        slots.push(slot);
    }
    Ok(slots)
}

/// One row of `E` as its reader observes it: fields the reader may not
/// see are withheld or redacted, never guessed.
pub struct DisclosedEntity<E> {
    entity: EntityId,
    slots: Slots,
    row: PhantomData<fn() -> E>,
}

impl<E> Clone for DisclosedEntity<E> {
    fn clone(&self) -> Self {
        Self {
            entity: self.entity,
            slots: self.slots.clone(),
            row: PhantomData,
        }
    }
}

impl<E> std::fmt::Debug for DisclosedEntity<E> {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("DisclosedEntity")
            .field("entity", &self.entity)
            .field("slots", &self.slots)
            .finish()
    }
}

impl<E> DisclosedEntity<E> {
    pub(crate) fn new(entity: EntityId, slots: Slots) -> Self {
        Self {
            entity,
            slots,
            row: PhantomData,
        }
    }

    pub fn entity(&self) -> EntityId {
        self.entity
    }

    pub(crate) fn slots(&self) -> &Slots {
        &self.slots
    }
}

impl<E: WorthEntity> DisclosedEntity<E> {
    pub fn id(&self) -> EntityRef<E> {
        EntityRef::new(self.entity).expect("rows are only disclosed from their entity's table")
    }
}

impl<E: WorthRow> DisclosedEntity<E> {
    /// The field as disclosed; `None` when the field is absent.
    pub fn field<T: FieldType>(&self, field: FieldRef<E, T>) -> Option<&DisclosedField> {
        self.slots.get(field.index()).and_then(Option::as_ref)
    }

    /// The field's value when it is disclosed in full; `None` when it is
    /// absent, withheld or redacted.
    pub fn value<T: FieldType>(&self, field: FieldRef<E, T>) -> Result<Option<T>, Error> {
        match self.field(field) {
            Some(DisclosedField::Value(value)) => Ok(Some(T::from_value(value)?)),
            _ => Ok(None),
        }
    }

    /// The whole row, when every present field is disclosed in full (a
    /// revealable secret decodes as its envelope).
    pub fn decode(&self) -> Result<E, Error> {
        let mut values = Vec::with_capacity(self.slots.len());
        for (index, slot) in self.slots.iter().enumerate() {
            values.push(match slot {
                None => None,
                Some(DisclosedField::Value(value)) => Some(value.clone()),
                Some(DisclosedField::Revealable(envelope)) => Some(Value::Secret(envelope.clone())),
                Some(DisclosedField::Withheld | DisclosedField::Redacted(_)) => {
                    return Err(Error::Withheld {
                        field: E::FIELDS[index].name(),
                    })
                }
            });
        }
        Ok(E::from_slots(&values)?)
    }
}
