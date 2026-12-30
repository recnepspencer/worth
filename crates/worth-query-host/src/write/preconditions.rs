//! Preconditions inside an action on a branch head, row stamp or field
//! value, judged only once the writer is known to observe them.

use worth_authz::{Ability, DisclosedOptional};
use worth_id::{EntityId, Stamp};
use worth_query_decl::{Declares, Entity, EntityRef, FieldRef, FieldType, WorthEntity};
use worth_relational::ExpectedHeadToken;
use worth_value::TypeFingerprint;

use super::Draft;
use crate::Error;

impl<P, A> Draft<'_, P, A> {
    /// Require the reviewed Home, branch, head and movement generation
    /// through publication. A mismatch returns [`Error::HeadMoved`] without
    /// retrying and prevents publication even if the caller ignores the
    /// error. A keyed replay skips the draft entirely.
    #[inline]
    pub fn expect_head(&mut self, expected: &ExpectedHeadToken) -> Result<(), Error> {
        self.inner.view.require_on_branch(Ability::Enter)?;
        Ok(self.inner.tx.expect_head(expected)?)
    }

    /// Commits only if row `id`'s newest stamp is still `stamp`. The row
    /// must be visible: a precondition on a row the writer may not see
    /// refuses exactly as one on an absent row ([`Error::NotFound`]).
    #[inline]
    pub fn expect_stamp<E: WorthEntity>(
        &mut self,
        id: EntityRef<E>,
        stamp: Option<Stamp>,
    ) -> Result<&mut Self, Error>
    where
        P: Declares<Entity, E>,
    {
        self.inner.expect_stamp_of(id.id(), stamp)?;
        Ok(self)
    }

    /// Commits only if `field` of row `id` still holds `expected` (`None`:
    /// absent or cleared), the whole field: an additive set's every
    /// member. The field must be disclosed to the writer in full, so a
    /// precondition can never confirm a guess at a withheld value
    /// ([`Error::Withheld`]). A field holding an evolving type does not
    /// build: a value stored in an earlier layout never equals the bytes of
    /// the value it reads back as. Nor does a row type that only shares the
    /// entity's name reach it: `field` must name the registered field's own
    /// type ([`Error::Unsupported`]).
    #[inline]
    pub fn expect_field<E: WorthEntity, T: FieldType, const I: u16>(
        &mut self,
        id: EntityRef<E>,
        field: FieldRef<E, T, I>,
        expected: Option<T>,
    ) -> Result<&mut Self, Error>
    where
        P: Declares<Entity, E>,
    {
        const {
            assert!(
                !T::IDENTITY.evolves(),
                "expect_field compares stored bytes, and a field holding an evolving type keeps earlier layouts as written; expect the row's stamp instead"
            )
        };
        let expected = match expected {
            Some(value) => value.write_slot()?,
            None => None,
        };
        self.inner
            .expect_cell(id.id(), (field.index(), T::IDENTITY), expected)?;
        Ok(self)
    }
}

impl crate::write::DraftCore<'_> {
    fn expect_stamp_of(&mut self, entity: EntityId, stamp: Option<Stamp>) -> Result<(), Error> {
        self.visible(entity)?;
        self.tx.expect_stamp(entity, stamp);
        Ok(())
    }

    fn expect_cell(
        &mut self,
        entity: EntityId,
        (field, identity): (usize, TypeFingerprint),
        expected: Option<worth_value::Value>,
    ) -> Result<(), Error> {
        let layout = self.core.lowered.layout(entity.table())?;
        layout.admit_byte_use(field, identity)?;
        self.visible(entity)?;
        let (aspect, _) = self.core.lowered.field_cell(entity.table(), field)?;
        // Compared only once the writer observes the cell in full, so a
        // precondition never confirms a guess at a withheld value; a
        // withheld cell is never read.
        let disclosed = self.view.fields(entity, &[aspect])?;
        if !matches!(
            disclosed.as_ref().map(|(_, cells)| cells.as_slice()),
            Some([DisclosedOptional::Present(_) | DisclosedOptional::Absent])
        ) {
            // `field_cell` above found the field, so its name is always found.
            let name = layout.fields.get(field).map_or("", |decl| decl.name());
            return Err(Error::Withheld { field: name });
        }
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
}
