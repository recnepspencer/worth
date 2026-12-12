//! One entity row as the reader observes it, decoded field by field
//! against the program's declaration.

use std::marker::PhantomData;

use worth_authz::{DisclosedField, DisclosedOptional, DisclosedRow, RowRef};
use worth_exec::{ChargedBytes, Work};
use worth_id::{EntityId, SchemaAspectId};
use worth_query_decl::{
    Disclosed, EntityRef, FieldDecl, FieldRef, FieldType, WorthEntity, WorthProjection, WorthRow,
};
use worth_relational::{DisclosedFields, ReadView};
use worth_value::Value;

use crate::home::Core;
use crate::schema::{holds, EntityLayout};
use crate::Error;

/// The declared fields of one row: `None` where an optional field is
/// absent, otherwise the field as disclosed.
pub(crate) type Slots = Vec<Option<DisclosedField>>;

/// All fields of the visible rows, in entity order.
pub(crate) fn disclose_rows(
    view: &ReadView,
    layout: &EntityLayout,
    ids: &[EntityId],
) -> Result<Vec<(RowRef, Slots)>, Error> {
    view.fields_many(ids, &layout.field_aspects())?
        .into_iter()
        .map(|(row, fields)| {
            let slots = layout
                .slots
                .iter()
                .zip(fields)
                .map(|(slot, verdict)| slot.disclosed(verdict))
                .collect::<Result<_, _>>()?;
            Ok((row, slots))
        })
        .collect()
}

/// Only the requested fields, in declaration slots.
pub(crate) fn disclose_fields(
    view: &ReadView,
    selection: (&EntityLayout, &[usize]),
    ids: &[EntityId],
) -> Result<Vec<(RowRef, Slots)>, Error> {
    let aspects = aspects(selection)?;
    let rows = view.fields_many(ids, &aspects)?;
    decode(selection, rows)
}

pub(crate) fn disclose_scan(
    view: &ReadView,
    selection: (&EntityLayout, &[usize]),
    cluster: Option<u64>,
    charge: Option<(&Work, ChargedBytes)>,
) -> Result<Vec<(RowRef, Slots)>, Error> {
    let rows = view.scan_fields(selection.0.table, cluster, &aspects(selection)?, charge)?;
    decode(selection, rows)
}

pub(crate) fn disclose_ordered(
    view: &ReadView,
    selection: (&EntityLayout, &[usize]),
    key: SchemaAspectId,
    ranges: &[(std::ops::Bound<Value>, std::ops::Bound<Value>)],
    charge: Option<(&Work, ChargedBytes)>,
) -> Result<Option<Vec<(RowRef, Slots)>>, Error> {
    let aspects = aspects(selection)?;
    view.ordered_fields(key, ranges, &aspects, charge)?
        .map(|rows| decode(selection, rows))
        .transpose()
}

fn aspects((layout, reads): (&EntityLayout, &[usize])) -> Result<Vec<SchemaAspectId>, Error> {
    reads.iter().map(|field| layout.aspect_of(*field)).collect()
}

pub(crate) fn decode(
    (layout, reads): (&EntityLayout, &[usize]),
    rows: Vec<DisclosedFields>,
) -> Result<Vec<(RowRef, Slots)>, Error> {
    rows.into_iter()
        .map(|(row, verdicts)| {
            let mut slots = vec![None; layout.slots.len()];
            for (&field, verdict) in reads.iter().zip(verdicts) {
                if let Some(at) = slots.get_mut(field) {
                    *at = layout.slot(field)?.disclosed(verdict)?;
                }
            }
            Ok((row, slots))
        })
        .collect()
}

/// Decode a projection in its own field order without allocating slots
/// for unrequested fields. Keep the entity reference for graph joins.
pub(crate) fn projected<M: WorthProjection>(
    view: &ReadView,
    layout: &EntityLayout,
    ids: &[EntityId],
) -> Result<Vec<(EntityRef<M::Of>, M)>, Error> {
    let aspects = aspects((layout, M::FIELDS))?;
    let rows = view.fields_many(ids, &aspects)?;
    let mut slots = Vec::with_capacity(M::FIELDS.len());
    rows.into_iter()
        .map(|(row, verdicts)| {
            slots.clear();
            for (&field, verdict) in M::FIELDS.iter().zip(verdicts) {
                slots.push(match layout.slot(field)?.disclosed(verdict)? {
                    None => None,
                    Some(DisclosedField::Value(value)) => Some(value),
                    Some(_) => {
                        let name = layout
                            .fields
                            .get(field)
                            .map_or(layout.name, FieldDecl::name);
                        return Err(Error::Withheld { field: name });
                    }
                });
            }
            Ok((EntityRef::new(row.entity())?, M::from_slots(&slots)?))
        })
        .collect()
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

    /// Disclosures by declared field index, in the same form as FieldPatch::iter.
    /// An absent or unselected slot carries no value.
    pub fn fields(&self) -> impl Iterator<Item = (usize, Option<&DisclosedField>)> + '_ {
        self.slots
            .iter()
            .enumerate()
            .map(|(i, slot)| (i, slot.as_ref()))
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
    /// [`PinnedSnapshot::view`](crate::PinnedSnapshot::view) answers for it.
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
