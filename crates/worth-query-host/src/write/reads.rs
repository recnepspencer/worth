//! Reads inside an attempt: a row as this attempt's own writes leave it,
//! field by field. Which fields the writer may read is judged on the head
//! the attempt began on (a row it created here it wrote itself): a field
//! the writer may not observe refuses ([`Error::Withheld`]), and a row it
//! may not see answers as absent, never told apart.

use worth_authz::DisclosedOptional;
use worth_id::{EntityId, TableId};
use worth_query_decl::{Declares, EntityRef, FieldRef, FieldType, WorthEntity};

use super::Draft;
use crate::Error;

impl<P, A> Draft<'_, P, A> {
    /// Row `id` as this attempt leaves it, or `None` when it is absent or
    /// invisible; refused when a field it holds is withheld from the writer.
    pub fn get<E: WorthEntity>(&mut self, id: EntityRef<E>) -> Result<Option<E>, Error>
    where
        P: Declares<E>,
    {
        let fields: Vec<usize> = (0..E::FIELDS.len()).collect();
        let Some(slots) = self.read_slots((E::ENTITY.table(), id.id()), &fields)? else {
            return Ok(None);
        };
        Ok(Some(E::from_slots(&slots)?))
    }

    /// Row `id` as this attempt leaves it; refused as
    /// [`Error::NotFound`] when absent or invisible.
    pub fn row<E: WorthEntity>(&mut self, id: EntityRef<E>) -> Result<E, Error>
    where
        P: Declares<E>,
    {
        self.get(id)?.ok_or(Error::NotFound(id.id()))
    }

    /// Field `field` of row `id` as this attempt leaves it: one aspect read;
    /// `None` when the field holds nothing; refused when the row is absent
    /// or the field is withheld from the writer.
    pub fn field<E: WorthEntity, T: FieldType, const I: u16>(
        &mut self,
        id: EntityRef<E>,
        field: FieldRef<E, T, I>,
    ) -> Result<Option<T>, Error>
    where
        P: Declares<E>,
    {
        let slots = self.read_slots((E::ENTITY.table(), id.id()), &[field.index()])?;
        let slot = slots.ok_or(Error::NotFound(id.id()))?;
        let value = slot.into_iter().next().flatten();
        Ok(value.map(|value| T::from_value(&value)).transpose()?)
    }

    /// The slots of `fields` of row `id` of `table`, in order, each
    /// field's disclosure judged before its cell is read.
    pub(super) fn read_slots(
        &mut self,
        (table, id): (TableId, EntityId),
        fields: &[usize],
    ) -> Result<Option<Vec<Option<worth_value::Value>>>, Error> {
        match self.visible(id) {
            Err(Error::NotFound(_)) => return Ok(None),
            seen => seen?,
        }
        if !self.tx.exists(id)? {
            return Ok(None);
        }
        let layout = self.core.lowered.layout(table)?;
        let aspects = (fields.iter())
            .map(|field| layout.aspect_of(*field))
            .collect::<Result<Vec<_>, _>>()?;
        if !self.log.created.contains(&id) {
            let verdicts = self.view.fields(id, &aspects)?;
            for (field, verdict) in fields
                .iter()
                .zip(verdicts.map(|(_, v)| v).unwrap_or_default())
            {
                if verdict == DisclosedOptional::Withheld {
                    let name = layout
                        .fields
                        .get(*field)
                        .map_or(layout.name, |decl| decl.name());
                    return Err(Error::Withheld { field: name });
                }
            }
        }
        let mut slots = Vec::with_capacity(fields.len());
        for (field, aspect) in fields.iter().zip(aspects) {
            let cell = self.tx.get(id, aspect)?.unwrap_or_default();
            let slot = layout.slots.get(*field).map(|slot| slot.value(&cell));
            slots.push(slot.transpose()?.flatten());
        }
        Ok(Some(slots))
    }
}
