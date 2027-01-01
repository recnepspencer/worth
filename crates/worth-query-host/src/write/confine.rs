//! Runtime confinement backstop for declared action writes, per-field
//! `written_by` / `initial` guards, and failed-subaction poisoning.

use worth_query_decl::lowering::{ActionDecl, ActionWrite};

use super::WriteLog;
use crate::{home::Core, Error};

/// Backstop for handwritten `Writes`, `WritesField`, and `WritableField`
/// implementations. A whole row covers every slot; individual fields do not
/// authorize whole-row operations; `written_by`-guarded fields credit the
/// active action or subaction via the Verus-verified `admit_slot_write` kernel.
pub(super) fn confine(core: &Core, decl: &ActionDecl, log: &WriteLog) -> Result<(), Error> {
    if log.poisoned {
        return Err(Error::unsupported(
            decl.name(),
            "a failed subaction poisoned this transaction; its writes cannot commit",
        ));
    }
    for entry in log.fields.attempts() {
        let fields = core
            .program
            .entity(entry.row)
            .map(|e| e.field_decls())
            .or_else(|| {
                core.program
                    .parts()
                    .records
                    .iter()
                    .find(|r| r.name() == entry.row)
                    .map(|r| r.field_decls())
            })
            .or_else(|| {
                core.program
                    .relations()
                    .iter()
                    .find(|r| r.name() == entry.row)
                    .map(|r| r.field_decls())
            });
        let refused = |action, field, reason| {
            Error::from(crate::WriteViolation {
                action,
                entity: entry.row,
                field,
                verb: entry.verb,
                reason,
            })
        };
        let permitted = decl.written().iter().any(|target| {
            let slot = match target {
                ActionWrite::Row(_) => None,
                ActionWrite::Field(field) => Some(field.index()),
            };
            worth_query_runtime::covers_attempt(target.row() == entry.row, slot, entry.slot)
        });
        if !worth_query_runtime::covers_edit(
            permitted,
            decl.edit_verb()
                .map(worth_query_decl::lowering::EditVerb::code),
            entry.verb.code(),
        ) {
            let field = entry.slot.and_then(|i| fields?.get(i)).map(|f| f.name());
            return Err(refused(decl.name(), field, crate::WriteReason::Undeclared));
        }
        let Some(fields) = fields else {
            continue;
        };
        let is_transition = entry.writer.is_none();
        match entry.slot {
            Some(idx) => {
                if let Some(field) = fields.get(idx) {
                    let writers = field.written_by_actions();
                    let has_writers = !writers.is_empty();
                    let writer_authorized = entry.writer.is_some_and(|w| writers.contains(&w));
                    if !worth_query_runtime::admit_slot_write(
                        is_transition,
                        has_writers,
                        writer_authorized,
                        field.has_initial(),
                        entry.born,
                        entry.matches_initial,
                    ) {
                        return Err(refused(
                            entry.writer.unwrap_or(decl.name()),
                            Some(field.name()),
                            if field.has_initial() && entry.born {
                                crate::WriteReason::InitialMismatch
                            } else {
                                crate::WriteReason::Guarded
                            },
                        ));
                    }
                }
            }
            None if entry.born => {
                for (idx, field) in fields.iter().enumerate() {
                    let writers = field.written_by_actions();
                    let has_writers = !writers.is_empty();
                    if !has_writers && !field.has_initial() {
                        continue;
                    }
                    let writer_authorized = entry.writer.is_some_and(|w| writers.contains(&w));
                    // `born` records a verified per-slot birth entry with the exact
                    // `matches_initial` result for every guarded field; never assume
                    // `born && has_initial` matched without that verification.
                    let verified_initial = entry.matches_initial
                        || log.fields.wrote.iter().any(|slot_entry| {
                            slot_entry.row == entry.row
                                && slot_entry.slot == Some(idx)
                                && slot_entry.writer == entry.writer
                                && slot_entry.born
                                && slot_entry.matches_initial
                        });
                    if !worth_query_runtime::admit_slot_write(
                        is_transition,
                        has_writers,
                        writer_authorized,
                        field.has_initial(),
                        true,
                        verified_initial,
                    ) {
                        return Err(refused(
                            entry.writer.unwrap_or(decl.name()),
                            Some(field.name()),
                            if field.has_initial() && entry.born {
                                crate::WriteReason::InitialMismatch
                            } else {
                                crate::WriteReason::Guarded
                            },
                        ));
                    }
                }
            }
            None => {}
        }
    }
    Ok(())
}
