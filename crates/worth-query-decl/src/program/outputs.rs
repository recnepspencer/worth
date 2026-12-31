//! Derived-output-in-field checks: authored entity fields and action inputs
//! cannot silently store a registered producer or recipe's derived struct
//! output without an explicit `#[worth(snapshot = "reason")]` justification.

use std::collections::BTreeMap;

use worth_value::TypeFingerprint;

use super::assemble::Catalog;
use crate::row::FieldDecl;
use crate::Error;

pub(super) fn check(catalog: &Catalog<'_>) -> Result<(), Error> {
    let mut outputs: BTreeMap<u64, Vec<(TypeFingerprint, &'static str)>> = BTreeMap::new();
    for producer in catalog.parts.producers {
        if producer.is_derived_struct_output() {
            let fp = producer.output();
            outputs
                .entry(fp.identity_tag())
                .or_default()
                .push((fp, producer.name()));
        }
    }

    for entity in catalog.parts.entities {
        // Answer rows, packed answer parts, and emitted rows legitimately carry
        // derived/answered output shapes.
        if entity.answers().is_some()
            || entity.part_of().is_some()
            || entity.emission_key().is_some()
        {
            continue;
        }
        for field in entity.field_decls() {
            check_field(entity.name(), field, &outputs)?;
        }
    }

    for action in catalog.parts.actions {
        for field in action.field_decls() {
            check_field(action.name(), field, &outputs)?;
        }
    }

    Ok(())
}

fn check_field(
    row: &'static str,
    field: &FieldDecl,
    outputs: &BTreeMap<u64, Vec<(TypeFingerprint, &'static str)>>,
) -> Result<(), Error> {
    if let Some(reason) = field.snapshot_reason() {
        if reason.trim().is_empty() {
            return Err(Error::invalid(
                row,
                format!(
                    "field `{}`: `snapshot` requires a non-empty reason explaining why a frozen copy is stored",
                    field.name()
                ),
            ));
        }
        return Ok(());
    }

    let mut matched: Option<&'static str> = None;
    field.visit_derived_structs(&mut |fp| {
        if matched.is_some() {
            return;
        }
        if let Some(candidates) = outputs.get(&fp.identity_tag())
            && let Some(&(_, producer)) = candidates.iter().find(|&&(out, _)| out == fp)
        {
            matched = Some(producer);
        }
    });

    if let Some(producer) = matched {
        return Err(Error::invalid(
            row,
            format!(
                "field `{}` stores derived output of producer `{producer}`; read the producer instead, or add `#[worth(snapshot = \"reason\")]` if a frozen point-in-time copy is required",
                field.name()
            ),
        ));
    }

    Ok(())
}
