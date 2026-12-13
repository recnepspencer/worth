//! The row set is part of the settled value and participates in equality.
//! Numeric table and aspect ids are stored in their canonical wire widths.

use super::{DerivedReads, Unproduced};
use std::collections::BTreeMap;
use worth_id::{SchemaAspectId, TableId};
use worth_value::{InlineBytes, Value};

pub(crate) type Emissions = BTreeMap<(u32, InlineBytes), BTreeMap<u32, Vec<Value>>>;

impl DerivedReads<'_, '_> {
    /// Adds a complete field image to this evaluation. Only the declared
    /// writer can address a table and a local key may appear just once.
    pub fn emit(
        &mut self,
        table: TableId,
        key: InlineBytes,
        fields: Vec<(SchemaAspectId, Vec<Value>)>,
    ) -> Result<(), Unproduced> {
        if self.emission_failed {
            return Err(Unproduced::refused("a previous emission failed"));
        }
        self.emission_failed = true;
        if self.schema.0.emitted.get(&table) != Some(&self.output)
            || self.emitted.contains_key(&(table.get(), key.clone()))
        {
            return Err(Unproduced::refused("undeclared or duplicate emitted row"));
        }
        let mut row = BTreeMap::new();
        for (aspect, values) in fields {
            if self.schema.derived().iter().any(|d| d.output == aspect)
                || row.insert(aspect.get(), values).is_some()
            {
                return Err(Unproduced::refused("duplicate or derived emitted field"));
            }
        }
        self.emitted.insert((table.get(), key), row);
        self.emission_failed = false;
        Ok(())
    }
}
