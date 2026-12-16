//! A field compared as its row stores it. A writer that leaves a spilled
//! field alone, or writes back what it holds, decides so by the field's
//! reference: it never reads the blob, so a write moves no media for a
//! field beside the one it names, and a writer refused a spilled field
//! moves what it would move were the field short.

use worth_id::{EntityId, SchemaAspectId};
use worth_value::Value;

use super::fields::FieldWrites;
use crate::rows::{aspect_key, require, StoredCell};
use crate::Error;

impl FieldWrites<'_> {
    /// Whether reading `aspect` of `entity` would read a spilled field's
    /// blob: one of its fields is spilled and not in memory.
    pub fn cold(&mut self, entity: EntityId, aspect: SchemaAspectId) -> Result<bool, Error> {
        Ok(self.stored(entity, aspect)?.is_some_and(|cell| cell.cold()))
    }

    /// Whether `aspect` of `entity` already holds `fields`, compared as
    /// stored: a spilled field by its reference, never by its bytes.
    pub fn holds(
        &mut self,
        entity: EntityId,
        aspect: SchemaAspectId,
        fields: Vec<Value>,
    ) -> Result<bool, Error> {
        let candidate = StoredCell::from_values(fields)?;
        Ok(self.stored(entity, aspect)? == Some(candidate))
    }

    fn stored(
        &mut self,
        entity: EntityId,
        aspect: SchemaAspectId,
    ) -> Result<Option<StoredCell>, Error> {
        if self.tx.schema.measured(aspect) {
            return Err(Error::UnknownAspect(aspect));
        }
        let placement = require(&mut self.tx.rows, entity)?;
        self.tx.rows.get(&aspect_key(placement, entity, aspect))
    }
}
