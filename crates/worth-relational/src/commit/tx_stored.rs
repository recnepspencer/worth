//! A field compared as its row stores it. A writer that leaves a spilled
//! field alone, or writes back what it holds, decides so by the field's
//! reference: it never reads the blob, so a write moves no media for a
//! field beside the one it names, and a writer refused a spilled field
//! moves what it would move were the field short.

use worth_id::{EntityId, SchemaAspectId};
use worth_value::Value;

use super::fields::FieldWrites;
use crate::rows::{aspect_key, require, StoredCell};
use crate::schema::{AspectMerge, Schema};
use crate::Error;

/// `fields` as `aspect` stores them: an additive set's members in the one
/// order every writer and every merge keeps ([`StoredCell::into_set`]), so a
/// write of the set a merge left is no change.
pub(super) fn stored_cell(
    schema: &Schema,
    aspect: SchemaAspectId,
    fields: Vec<Value>,
) -> Result<StoredCell, Error> {
    let cell = StoredCell::from_values(fields)?;
    match schema.aspect(aspect).map(|decl| decl.merge()) {
        Ok(AspectMerge::AdditiveSet) => cell.into_set(),
        _ => Ok(cell),
    }
}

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
        let candidate = stored_cell(&self.tx.schema, aspect, fields)?;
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
