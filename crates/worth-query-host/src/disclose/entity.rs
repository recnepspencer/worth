//! One entity row as the reader observes it, decoded field by field
//! against the program's declaration.

use std::marker::PhantomData;

use worth_authz::{DisclosedField, DisclosedOptional, DisclosedRow, RowRef};
use worth_id::{EntityId, SchemaAspectId};
use worth_query_decl::{
    Disclosed, EntityRef, FieldDecl, FieldRef, FieldType, WorthEntity, WorthRow,
};
use worth_relational::ReadView;
use worth_value::Value;

use crate::home::Core;
use crate::schema::{holds, EntityLayout};
use crate::Error;

/// The declared fields of one row: `None` where an optional field is
/// absent, otherwise the field as disclosed.
pub(crate) type Slots = Vec<Option<DisclosedField>>;

/// The fields of `entity` as `view` discloses them, with the row they are
/// disclosed on, or `None` when the entity is absent or invisible: the two
/// are never told apart. One placement lookup and one bundle read answer
/// every field; a field the reader may not observe is never read.
pub(crate) fn disclose_row(
    view: &ReadView,
    layout: &EntityLayout,
    entity: EntityId,
) -> Result<Option<(RowRef, Slots)>, Error> {
    let every: Vec<usize> = (0..layout.slots.len()).collect();
    disclose_fields(view, (layout, &every), entity)
}

/// [`disclose_row`] reading only the fields `reads` (ascending): every
/// other slot is `None`, and its aspect is never read.
pub(crate) fn disclose_fields(
    view: &ReadView,
    (layout, reads): (&EntityLayout, &[usize]),
    entity: EntityId,
) -> Result<Option<(RowRef, Slots)>, Error> {
    let aspects = (reads.iter())
        .map(|field| layout.aspect_of(*field))
        .collect::<Result<Vec<_>, _>>()?;
    let Some((row, verdicts)) = view.fields(entity, &aspects)? else {
        return Ok(None);
    };
    let mut slots = vec![None; layout.slots.len()];
    for (field, verdict) in reads.iter().zip(verdicts) {
        if let (Some(slot), Some(at)) = (layout.slots.get(*field), slots.get_mut(*field)) {
            *at = slot.disclosed(verdict)?;
        }
    }
    Ok(Some((row, slots)))
}

/// A field as the reader observes it, from its disclosed `slot`.
pub(crate) fn observed<T: FieldType>(slot: Option<&DisclosedField>) -> Result<Disclosed<T>, Error> {
    Ok(match slot {
        None => Disclosed::Absent,
        Some(DisclosedField::Value(value)) => Disclosed::Present(T::from_value(value)?),
        Some(
            DisclosedField::Withheld | DisclosedField::Redacted(_) | DisclosedField::Revealable(_),
        ) => Disclosed::Withheld,
    })
}

/// The declared fields of a disclosed aspect record, which keeps every
/// field in its own row.
pub(crate) fn record_slots(fields: &[FieldDecl], row: &DisclosedRow) -> Slots {
    (fields.iter().enumerate())
        .map(|(index, field)| match row.field(index) {
            Some(DisclosedField::Value(value)) if !holds(field.shape().kind(), value) => None,
            other => other.cloned(),
        })
        .collect()
}

/// The stored cell of field `field` of row `entity`, once the reader is
/// known to observe it in full; a precondition may compare it without
/// confirming a guess at a withheld value.
pub(crate) fn disclosed_cell(
    core: &Core,
    view: &ReadView,
    entity: EntityId,
    field: usize,
) -> Result<(SchemaAspectId, usize), Error> {
    let (aspect, position) = core.lowered.field_cell(entity.table(), field)?;
    match view.optional(entity, aspect, position)? {
        // `field_cell` above found the field, so its name is always found.
        DisclosedOptional::Withheld => Err(Error::Withheld {
            field: (core.lowered.layout(entity.table())?.fields.get(field))
                .map_or("", FieldDecl::name),
        }),
        DisclosedOptional::Present(_) | DisclosedOptional::Absent => Ok((aspect, position)),
    }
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

    pub(crate) fn slots_mut(&mut self) -> &mut Slots {
        &mut self.slots
    }
}

impl<E: WorthEntity> DisclosedEntity<E> {
    /// The row's typed reference; refused when the row was disclosed from
    /// another table than `E`'s.
    pub fn id(&self) -> Result<EntityRef<E>, Error> {
        Ok(EntityRef::new(self.entity)?)
    }

    /// The row as its [`WorthEntity::View`]: what
    /// [`PinnedSnapshot::row`](crate::PinnedSnapshot::row) answers for it.
    pub fn view(&self) -> Result<E::View, Error> {
        Ok(E::view(&self.slots)?)
    }
}

impl<E: WorthRow> DisclosedEntity<E> {
    /// The field as disclosed; `None` when the field is absent.
    pub fn field<T: FieldType, const I: u16>(
        &self,
        field: FieldRef<E, T, I>,
    ) -> Option<&DisclosedField> {
        self.slots.get(field.index()).and_then(Option::as_ref)
    }

    /// The field as the reader observes it: [`Disclosed::Present`] with its
    /// value when disclosed in full, [`Disclosed::Absent`] when disclosed
    /// and holding nothing, and [`Disclosed::Withheld`] when the reader may
    /// not observe it (a secret seen only as its summary included), which
    /// never tells whether it holds a value.
    pub fn value<T: FieldType, const I: u16>(
        &self,
        field: FieldRef<E, T, I>,
    ) -> Result<Disclosed<T>, Error> {
        observed(self.field(field))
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
                // The slots are laid out from `E::FIELDS`, so the name is
                // always found.
                Some(DisclosedField::Withheld | DisclosedField::Redacted(_)) => {
                    return Err(Error::Withheld {
                        field: E::FIELDS.get(index).map_or("", FieldDecl::name),
                    })
                }
            });
        }
        Ok(E::from_slots(&values)?)
    }
}
