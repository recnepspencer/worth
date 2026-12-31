//! The row image owned by one terminal writer before replacement.
use super::{
    refusal::{codec, Engine},
    Evaluation, ProducerStop,
};
use crate::schema::EntityLayout;
use worth_query_decl::lowering::{FieldRef, FieldType, WorthKey};
use worth_query_decl::{lowering::EmittedEntity, EntityRef};
use worth_relational::{DepartingRow, EntityLineage, ProducerDefect};
use worth_value::Value;

/// One prior slot. Its key is local to this subject and table. The entity
/// and any disclosed lineage describe the old holder.
// v2-guard: plain-data
pub struct Departing<E: EmittedEntity, C> {
    access: super::dispatch::Departure<C>,
    key: <E as EmittedEntity>::Key,
    pub entity: EntityRef<E>,
    pub lineage: Option<EntityLineage<EntityRef<E>>>,
    labels: &'static [worth_query_decl::lowering::FieldId],
    /// None for a field that another node derives.
    fields: Vec<Option<Option<Value>>>,
}

impl<E: EmittedEntity, C> Departing<E, C> {
    /// Reuse this key to survive, or pass it to a split or merge.
    pub fn key(&self) -> &<E as EmittedEntity>::Key {
        &self.key
    }

    /// Read a field supplied by the writer. Derived fields belong to other nodes.
    pub fn field<T: FieldType, const I: u16>(
        &self,
        field: FieldRef<E, T, I>,
    ) -> Result<T, ProducerStop>
    where
        C: worth_query_decl::lowering::ReadsDeparting<E, I>,
    {
        self.access.admit(field.id())?;
        if T::CONTENT.labels && !self.labels.contains(&field.id()) {
            return Err(self.access.fail(ProducerDefect::Undeclared));
        }
        let value = self.fields.get(field.index()).and_then(Option::as_ref);
        let value = value.ok_or_else(|| self.access.fail(ProducerDefect::Undeclared))?;
        let value = T::read_slot(value.as_ref(), field.name());
        value.map_err(|_| self.access.fail(ProducerDefect::Codec))
    }
}

impl Evaluation<'_, '_, '_> {
    /// This terminal writer's prior committed slots of `E`, in key order.
    /// A merge also shows the slots only its source holds. A second
    /// evaluation sees the target's alone if the merged inputs consume or
    /// omit one. This never observes current-wave output.
    pub(super) fn departing<E: EmittedEntity, C>(
        &mut self,
        access: &super::dispatch::Departure<C>,
    ) -> Engine<Vec<Departing<E, C>>> {
        let table = E::ENTITY.table();
        let layout = self
            .inputs
            .emitted
            .get(&table)
            .filter(|_| self.declares::<E>())
            .ok_or(ProducerDefect::Undeclared)?;
        let aspects: Vec<_> = layout
            .field_slots()
            .zip(layout.fields())
            .filter(|(_, f)| !f.is_derived())
            .map(|(s, _)| s.aspect())
            .collect();
        self.reads
            .borrow_mut()
            .departing(table, &aspects)?
            .into_iter()
            .map(|row| decode(layout, row, self.inputs.labels, access.clone()))
            .collect()
    }
}

fn decode<E: EmittedEntity, C>(
    layout: &EntityLayout,
    row: DepartingRow,
    labels: &'static [worth_query_decl::lowering::FieldId],
    access: super::dispatch::Departure<C>,
) -> Engine<Departing<E, C>> {
    let entity = EntityRef::new(row.entity).map_err(codec)?;
    let lineage = row.lineage.map(|lineage| lineage.of(entity));
    let mut cells = row.fields.into_iter();
    let mut fields = Vec::with_capacity(layout.field_slots().len());
    for (slot, field) in layout.field_slots().zip(layout.fields()) {
        fields.push(match field.is_derived() {
            true => None,
            false => {
                let cell = cells.next().ok_or(ProducerDefect::MissingRow)?;
                Some(slot.value(&cell).map_err(codec)?)
            }
        });
    }
    Ok(Departing {
        access,
        labels,
        key: <E as EmittedEntity>::Key::decode_key(&row.key).map_err(codec)?,
        entity,
        lineage,
        fields,
    })
}
