//! Preconditions and naming inside an action: optimistic checks on a
//! row's stamp or one field, judged only once the writer is known to
//! observe them, and persistent names given to the action's rows.

use worth_id::{EntityId, Stamp};
use worth_query_decl::{Declares, EntityRef, FieldRef, FieldType, WorthEntity, Writes};
use worth_relational::{Birth, EntityName, NameSpec, NamingBatch, OfEntity};

use super::Draft;
use crate::Error;

impl<P, A> Draft<'_, P, A> {
    /// Commits only if row `id`'s newest stamp is still `stamp`. The row
    /// must be visible: a precondition on a row the writer may not see
    /// refuses exactly as one on an absent row ([`Error::NotFound`]).
    pub fn expect_stamp<E: WorthEntity>(
        &mut self,
        id: EntityRef<E>,
        stamp: Option<Stamp>,
    ) -> Result<&mut Self, Error>
    where
        P: Declares<E>,
    {
        self.expect_stamp_of(id.id(), stamp)?;
        Ok(self)
    }

    /// Commits only if `field` of row `id` still holds `expected` (`None`:
    /// absent or cleared), the whole field: an additive set's every
    /// member. The field must be disclosed to the writer in full, so a
    /// precondition can never confirm a guess at a withheld value
    /// ([`Error::Withheld`]).
    pub fn expect_field<E: WorthEntity, T: FieldType, const I: u16>(
        &mut self,
        id: EntityRef<E>,
        field: FieldRef<E, T, I>,
        expected: Option<T>,
    ) -> Result<&mut Self, Error>
    where
        P: Declares<E>,
    {
        let expected = match expected {
            Some(value) => value.write_slot()?,
            None => None,
        };
        self.expect_cell(id.id(), field.index(), expected)?;
        Ok(self)
    }

    fn expect_stamp_of(&mut self, entity: EntityId, stamp: Option<Stamp>) -> Result<(), Error> {
        self.visible(entity)?;
        self.tx.expect_stamp(entity, stamp);
        Ok(())
    }

    fn expect_cell(
        &mut self,
        entity: EntityId,
        field: usize,
        expected: Option<worth_value::Value>,
    ) -> Result<(), Error> {
        self.visible(entity)?;
        let (aspect, _) = crate::disclose::disclosed_cell(self.core, self.view, entity, field)?;
        let layout = self.core.lowered.layout(entity.table())?;
        let slot = (layout.slots.get(field)).ok_or(Error::unsupported(
            layout.name,
            "a field past the entity's declared fields",
        ))?;
        // The cell the field is stored as; nothing is the empty cell.
        let cell = expected.map(|value| slot.cell(&value)).transpose()?;
        self.tx
            .expect_cell(entity, aspect, cell.unwrap_or_default());
        Ok(())
    }

    /// Gives row `id` a persistent name of declared scheme `scheme`, born
    /// from `occurrence` (the stable bytes that identify how it arose).
    pub fn name_entity<E: WorthEntity>(
        &mut self,
        id: EntityRef<E>,
        scheme: &'static str,
        occurrence: &[u8],
    ) -> Result<(EntityName, Birth), Error>
    where
        P: Declares<E>,
        A: Writes<E>,
    {
        self.visible(id.id())?;
        let spec = NameSpec::new(self.core.lowered.scheme(scheme)?, occurrence);
        Ok(self.tx.name_entity(id.id(), &spec)?)
    }

    /// Applies a naming batch (splits, merges, preserves and retirements),
    /// answering each operation's output names.
    pub fn rename(&mut self, batch: &NamingBatch<OfEntity>) -> Result<Vec<Vec<EntityName>>, Error> {
        Ok(self.tx.name(batch)?)
    }
}
