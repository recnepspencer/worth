use crate::boundary::errors::WorthSignalJsError;
use crate::expression::model::SignalValue;

use super::super::aspects::{checked_grid_cells, checked_packed_capacity};
use super::super::state::KeyedTarget;
use super::super::RuntimeCore;

impl RuntimeCore {
    pub fn read_keyed_value(
        &mut self,
        family_id: &str,
        key: &str,
    ) -> Result<SignalValue, WorthSignalJsError> {
        let id = if self.lock_store()?.recipe_families.contains_key(family_id) {
            self.ensure_recipe_key(family_id, key)?
        } else {
            self.ensure_source_key(family_id, key, None)?
        };
        self.read_value(&id)
    }

    pub fn read_keyed_values(
        &mut self,
        family_id: &str,
        keys: Vec<String>,
    ) -> Result<Vec<SignalValue>, WorthSignalJsError> {
        let mut values = Vec::with_capacity(keys.len());
        for key in keys {
            values.push(self.read_keyed_value(family_id, &key)?);
        }
        Ok(values)
    }

    pub fn read_keyed_values_packed_fields(
        &mut self,
        family_id: &str,
        keys: Vec<String>,
        fields: Vec<String>,
    ) -> Result<Vec<f32>, WorthSignalJsError> {
        let targets = self.ensure_keyed_targets(family_id, &keys)?;
        self.bulk_evaluate_targets(&targets)?;
        let mut packed = Vec::with_capacity(keys.len().saturating_mul(fields.len()));
        self.pack_fields_from_targets(&targets, &fields, &mut packed)?;
        Ok(packed)
    }

    pub fn read_keyed_grid_packed_fields(
        &mut self,
        family_id: &str,
        columns: u32,
        rows: u32,
        fields: Vec<String>,
    ) -> Result<Vec<f32>, WorthSignalJsError> {
        let targets = self.ensure_keyed_grid_targets(family_id, columns, rows)?;
        self.bulk_evaluate_targets(&targets)?;
        let mut packed = Vec::with_capacity(checked_packed_capacity(columns, rows, fields.len())?);
        self.pack_fields_from_targets(&targets, &fields, &mut packed)?;
        Ok(packed)
    }

    pub fn read_keyed_rect_packed_fields(
        &mut self,
        family_id: &str,
        columns: u32,
        rows: u32,
        row: u32,
        start_column: u32,
        width: u32,
        height: u32,
        fields: Vec<String>,
    ) -> Result<Vec<f32>, WorthSignalJsError> {
        if row >= rows || start_column >= columns {
            return Ok(Vec::new());
        }
        let targets = self.ensure_keyed_rect_targets(
            family_id,
            columns,
            rows,
            row,
            start_column,
            width,
            height,
        )?;
        let clamped_width = width.min(columns.saturating_sub(start_column));
        let clamped_height = height.min(rows.saturating_sub(row));
        self.bulk_evaluate_targets(&targets)?;
        let mut packed = Vec::with_capacity(checked_packed_capacity(
            clamped_width,
            clamped_height,
            fields.len(),
        )?);
        self.pack_fields_from_targets(&targets, &fields, &mut packed)?;
        Ok(packed)
    }

    pub fn prewarm_keyed_grid(
        &mut self,
        family_id: &str,
        columns: u32,
        rows: u32,
    ) -> Result<(), WorthSignalJsError> {
        let targets = self.ensure_keyed_grid_targets(family_id, columns, rows)?;
        self.bulk_evaluate_targets(&targets)
    }

    fn pack_fields_from_targets(
        &mut self,
        targets: &[KeyedTarget],
        fields: &[String],
        packed: &mut Vec<f32>,
    ) -> Result<(), WorthSignalJsError> {
        let store = self.lock_store()?;
        for target in targets {
            let object = match store.read_value(&target.id) {
                Some(SignalValue::Object(entries)) => entries,
                Some(other) => {
                    return Err(WorthSignalJsError::invalid_input(format!(
                        "target `{}` is not an object value: {other:?}",
                        target.id
                    )));
                }
                None => {
                    return Err(WorthSignalJsError::invalid_input(format!(
                        "missing stored value for `{}`",
                        target.id
                    )));
                }
            };
            for field in fields {
                let Some((_, value)) = object.iter().find(|(candidate, _)| candidate == field)
                else {
                    return Err(WorthSignalJsError::invalid_input(format!(
                        "target `{}` is missing numeric field `{field}`",
                        target.id
                    )));
                };
                match value {
                    SignalValue::Number(number) => packed.push(*number as f32),
                    other => {
                        return Err(WorthSignalJsError::invalid_input(format!(
                            "target `{}` field `{field}` is not numeric: {other:?}",
                            target.id
                        )));
                    }
                }
            }
        }
        Ok(())
    }

    fn bulk_evaluate_targets(&mut self, targets: &[KeyedTarget]) -> Result<(), WorthSignalJsError> {
        if targets.is_empty() {
            return Ok(());
        }
        let evaluator = super::super::evaluation::evaluator(
            &self.store,
            &self.callback_diagnostics,
            &self.nodes_by_id,
            &self.catalog,
        );
        let nodes = targets.iter().map(|target| target.node).collect::<Vec<_>>();
        let _ = self
            .runtime
            .targets(nodes)
            .read_many(&self.store, &evaluator)
            .map_err(WorthSignalJsError::from)?;
        Ok(())
    }

    fn ensure_keyed_targets(
        &mut self,
        family_id: &str,
        keys: &[String],
    ) -> Result<Vec<KeyedTarget>, WorthSignalJsError> {
        let mut targets = Vec::with_capacity(keys.len());
        for key in keys {
            let id = self.ensure_keyed_entry(family_id, key)?;
            let node = self.node_for_id(&id)?;
            targets.push(KeyedTarget { id, node });
        }
        Ok(targets)
    }

    fn ensure_keyed_grid_targets(
        &mut self,
        family_id: &str,
        columns: u32,
        rows: u32,
    ) -> Result<Vec<KeyedTarget>, WorthSignalJsError> {
        let mut targets = Vec::with_capacity(checked_grid_cells(columns, rows)?);
        for row in 0..rows {
            for column in 0..columns {
                let key = format!("tile-{column}-{row}");
                let id = self.ensure_keyed_entry(family_id, &key)?;
                let node = self.node_for_id(&id)?;
                targets.push(KeyedTarget { id, node });
            }
        }
        Ok(targets)
    }

    fn ensure_keyed_rect_targets(
        &mut self,
        family_id: &str,
        columns: u32,
        rows: u32,
        row: u32,
        start_column: u32,
        width: u32,
        height: u32,
    ) -> Result<Vec<KeyedTarget>, WorthSignalJsError> {
        if row >= rows || start_column >= columns {
            return Ok(Vec::new());
        }
        let clamped_width = width.min(columns.saturating_sub(start_column));
        let clamped_height = height.min(rows.saturating_sub(row));
        let mut targets = Vec::with_capacity(checked_grid_cells(clamped_width, clamped_height)?);
        for row_offset in 0..clamped_height {
            let current_row = row + row_offset;
            for column_offset in 0..clamped_width {
                let current_column = start_column + column_offset;
                let key = format!("tile-{current_column}-{current_row}");
                let id = self.ensure_keyed_entry(family_id, &key)?;
                let node = self.node_for_id(&id)?;
                targets.push(KeyedTarget { id, node });
            }
        }
        Ok(targets)
    }
}
