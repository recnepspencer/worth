//! One optional field as the audience observes it: present, absent, or
//! withheld, where withheld never tells which of the other two it is.

use worth_authz::DisclosedOptional;
use worth_id::{EntityId, SchemaAspectId};
use worth_value::Value;

use super::lookup::DisclosedLookup;
use super::ReadView;
use crate::Error;

impl ReadView {
    /// Field `field` of `aspect` of `entity`, absent when the entity holds
    /// no `aspect` row. A field the audience may not
    /// observe, of a row it may not see or a secret it may not reveal,
    /// is `Withheld` whether it is set or not; the stored value is read
    /// only once the field is known to be disclosed.
    pub fn optional(
        &self,
        entity: EntityId,
        aspect: SchemaAspectId,
        field: usize,
    ) -> Result<DisclosedOptional<Value>, Error> {
        let shape = self.shape(aspect)?;
        self.disclose(|disclosure| {
            let DisclosedLookup::Visible(at) = self.locate_in(entity, disclosure)? else {
                return Ok(DisclosedOptional::Withheld);
            };
            let row = disclosure.row(at.row(), &shape)?;
            let stored = self.stored(&at, aspect)?;
            Ok(row.optional(field, || stored.and_then(|row| row.get(field).cloned())))
        })
    }
}
