//! Field write-authority checks (`written_by` and `initial`) during program assembly.

use super::super::assemble::Catalog;
use crate::{decl::ActionWrite, decl::RowScope, Error};

/// Verifies `written_by` and `initial` rules across actions, records, home entities,
/// and branch rows:
/// - Records, home entities, and action inputs never carry `written_by` or `initial`.
/// - Every `written_by` writer is a registered program action that declares a write
///   to that row or field.
pub(super) fn check_field_authority(catalog: &Catalog<'_>) -> Result<(), Error> {
    let parts = catalog.parts;
    for action in parts.actions {
        for field in action.field_decls() {
            if !field.written_by_actions().is_empty() || field.has_initial() {
                return Err(Error::invalid(
                    format!("{}.{}", action.name(), field.name()),
                    "`written_by` and `initial` are not permitted on action inputs",
                ));
            }
        }
    }
    for record in parts.records {
        for field in record.field_decls() {
            if !field.written_by_actions().is_empty() || field.has_initial() {
                return Err(Error::invalid(
                    format!("{}.{}", record.name(), field.name()),
                    "`written_by` and `initial` are not permitted on records",
                ));
            }
        }
    }
    for entity in parts.entities {
        if entity.scope() == RowScope::Home {
            for field in entity.field_decls() {
                if !field.written_by_actions().is_empty() || field.has_initial() {
                    return Err(Error::invalid(
                        format!("{}.{}", entity.name(), field.name()),
                        "`written_by` and `initial` are not permitted on home entities",
                    ));
                }
            }
        }
    }
    for (&row_name, &fields) in &catalog.rows {
        for (field_idx, field) in fields.iter().enumerate() {
            for &writer in field.written_by_actions() {
                let Some(writer_action) = parts.actions.iter().find(|a| a.name() == writer) else {
                    return Err(Error::Undeclared {
                        by: format!("{row_name}.{}", field.name()),
                        missing: writer.into(),
                        list: "actions",
                    });
                };
                let declares_write = writer_action.written().iter().any(|target| match target {
                    ActionWrite::Row(name) => *name == row_name,
                    ActionWrite::Field(f) => f.row() == row_name && f.index() == field_idx,
                });
                if !declares_write {
                    return Err(Error::invalid(
                        format!("{row_name}.{}", field.name()),
                        format!(
                            "`written_by` writer `{writer}` does not declare a write to `{row_name}.{}`",
                            field.name()
                        ),
                    ));
                }
            }
        }
    }
    Ok(())
}
