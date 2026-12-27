//! The row image owned by one terminal writer before replacement.
use super::{refusal, ProducerReads};
use crate::schema::EntityLayout;
use worth_query_decl::{EntityRef, FieldRef, FieldType, WorthEntity};
use worth_relational::{DepartingRow, EntityLineage, Unproduced};
use worth_value::{InlineBytes, Value};

/// One prior slot. Its key is local to this subject and table. The entity
/// and any disclosed lineage describe the old holder.
// v2-guard: plain-data
pub struct Departing<E: WorthEntity> {
    key: InlineBytes,
    pub entity: EntityRef<E>,
    pub lineage: Option<EntityLineage<EntityRef<E>>>,
    /// None for a field that another node derives.
    fields: Vec<Option<Option<Value>>>,
}

impl<E: WorthEntity> Departing<E> {
    /// Reuse this key to survive, or pass it to a split or merge.
    pub fn key(&self) -> &[u8] {
        self.key.as_bytes()
    }

    /// Read a field supplied by the writer. Derived fields belong to other nodes.
    pub fn field<T: FieldType, const I: u16>(
        &self,
        field: FieldRef<E, T, I>,
    ) -> Result<T, Unproduced> {
        let value = self.fields.get(field.index()).and_then(Option::as_ref);
        let value = value.ok_or_else(|| Unproduced::refused("expected an emitted field"))?;
        T::read_slot(value.as_ref(), field.name()).map_err(refusal)
    }
}

impl ProducerReads<'_, '_, '_> {
    /// This terminal writer's prior committed slots of `E`, in key order.
    /// A merge also shows the slots only its source holds. A second
    /// evaluation sees the target's alone if the merged inputs consume or
    /// omit one. This never observes current-wave output.
    pub fn departing<E: WorthEntity>(&mut self) -> Result<Vec<Departing<E>>, Unproduced> {
        let table = E::ENTITY.table();
        let layout = self
            .inputs
            .emitted
            .get(&table)
            .filter(|_| self.declares::<E>())
            .ok_or_else(|| Unproduced::refused("undeclared emitted table"))?;
        let aspects: Vec<_> = layout
            .slots
            .iter()
            .zip(layout.fields)
            .filter(|(_, f)| f.derivation().is_none())
            .map(|(s, _)| s.aspect)
            .collect();
        self.reads
            .departing(table, &aspects)?
            .into_iter()
            .map(|row| decode(layout, row))
            .collect()
    }
}

fn decode<E: WorthEntity>(
    layout: &EntityLayout,
    row: DepartingRow,
) -> Result<Departing<E>, Unproduced> {
    let entity = EntityRef::new(row.entity).map_err(refusal)?;
    let lineage = row.lineage.map(|l| EntityLineage {
        entity,
        name: l.name,
        parents: l.parents,
        successors: l.successors,
    });
    let mut cells = row.fields.into_iter();
    let mut fields = Vec::with_capacity(layout.slots.len());
    for (slot, field) in layout.slots.iter().zip(layout.fields) {
        fields.push(match field.derivation() {
            Some(_) => None,
            None => {
                let missing = || Unproduced::refused("missing emitted field");
                let cell = cells.next().ok_or_else(missing)?;
                Some(slot.value(&cell).map_err(refusal)?)
            }
        });
    }
    Ok(Departing {
        key: row.key,
        entity,
        lineage,
        fields,
    })
}
