//! Concrete schema image owners in the canonical authoritative projection.
use super::*;
use contracts::schema::data::continuity::diff_atoms::schema_change_text::{
    SchemaChangeText, SchemaChangeTextOwnerPort as _,
};
use worth_relational_contracts::internal_port as contracts;
pub mod admission;
pub(in super::super) use admission::prepare_canonical_readmission;
#[cfg(test)]
pub(in super::super) use admission::prepare_readmission;
use contracts::schema::data::authority_snapshot::{
    SchemaAuthorityKindSnapshot, SchemaAuthorityRelationSnapshot,
};
use contracts::schema::data::continuity::diff_atoms::SchemaDiffAtom;
use contracts::schema::data::continuity::transition_classification::SchemaStratum;
use contracts::schema::data::{SchemaId, SchemaVersionId};

/// The positional snapshot wire (`authority_snapshot::encoding`). A kind
/// whose schema slot is `nil` decodes its own clone of the primary schema id.
pub(super) fn authority(
    value: BorrowedPayload<'_>,
    request: &ExecutionRequest<'_, '_>,
) -> Result<OwnerAllocation, Refusal> {
    let mut bytes = OwnerAllocation::default();
    let mut primary = 0_u64;
    let mut slot = 0_usize;
    value.elements(request, |value| {
        let quote = match slot {
            0 if !value.is_none() => {
                let quote = text(value, request)?;
                primary = quote.retained;
                quote
            }
            2 => vector::<SchemaAuthorityKindSnapshot>(value, request, |value| {
                kind(value, primary, request)
            })?,
            3 => vector::<SchemaAuthorityRelationSnapshot>(value, request, |value| {
                kind(value, primary, request)
            })?,
            4 => vector::<contracts::derived_relation::definition::DerivedRelationDefinitionParts>(
                value,
                request,
                |value| derived(value, request),
            )?,
            5 => vector::<
                contracts::projected_member_domain::definition::ProjectedMemberDomainParts,
            >(value, request, |value| projected(value, request))?,
            6 => super::content_schema::quote(value, request)?,
            7 => vector::<
                contracts::schema::data::naming_schemes::SchemaAuthorityNamingSchemeSnapshot,
            >(value, request, |value| naming_scheme(value, request))?,
            8 => vector::<
                contracts::schema::data::naming_schemes::SchemaAuthorityKindNamingBindingSnapshot,
            >(value, request, |value| kind_naming_binding(value, request))?,
            _ => OwnerAllocation::default(),
        };
        slot += 1;
        add(&mut bytes, quote)
    })?;
    Ok(bytes)
}
/// `[kind_id, kind_name, schema, ...]`: the name and the schema id it owns.
fn kind(
    value: BorrowedPayload<'_>,
    primary: u64,
    request: &ExecutionRequest<'_, '_>,
) -> Result<OwnerAllocation, Refusal> {
    let mut bytes = OwnerAllocation::default();
    let mut slot = 0_usize;
    value.elements(request, |value| {
        match slot {
            1 => add(&mut bytes, text(value, request)?)?,
            2 if value.is_none() => add(&mut bytes, primary)?,
            2 => {
                let mut pair = 0_usize;
                value.elements(request, |value| {
                    if pair == 0 {
                        add(&mut bytes, text(value, request)?)?;
                    }
                    pair += 1;
                    Ok(())
                })?;
            }
            _ => {}
        }
        slot += 1;
        Ok(())
    })?;
    Ok(bytes)
}
fn identity(
    value: BorrowedPayload<'_>,
    request: &ExecutionRequest<'_, '_>,
) -> Result<OwnerAllocation, Refusal> {
    let mut bytes = OwnerAllocation::default();
    value.fields(request, |field, value| {
        if matches!(field, "schema" | "name") {
            add(&mut bytes, text(value, request)?)?;
        }
        Ok(())
    })?;
    Ok(bytes)
}
fn domain(
    value: BorrowedPayload<'_>,
    request: &ExecutionRequest<'_, '_>,
) -> Result<OwnerAllocation, Refusal> {
    if !value.is_map() {
        return Ok(OwnerAllocation::default());
    }
    let mut bytes = OwnerAllocation::default();
    value.fields(request, |field, value| {
        if field == "projected" {
            add(&mut bytes, identity(value, request)?)?;
        }
        Ok(())
    })?;
    Ok(bytes)
}
pub(super) fn naming_scheme(
    value: BorrowedPayload<'_>,
    request: &ExecutionRequest<'_, '_>,
) -> Result<OwnerAllocation, Refusal> {
    let mut bytes = OwnerAllocation::default();
    value.fields(request, |field, value| {
        add(
            &mut bytes,
            match field {
                "scheme_id" | "subject_name" => text(value, request)?,
                "ordered_roles" => vector::<String>(value, request, |value| text(value, request))?,
                _ => OwnerAllocation::default(),
            },
        )
    })?;
    Ok(bytes)
}
pub(super) fn kind_naming_binding(
    value: BorrowedPayload<'_>,
    request: &ExecutionRequest<'_, '_>,
) -> Result<OwnerAllocation, Refusal> {
    let mut bytes = OwnerAllocation::default();
    value.fields(request, |field, value| {
        if field == "scheme_id" {
            add(&mut bytes, text(value, request)?)?;
        }
        Ok(())
    })?;
    Ok(bytes)
}
pub(super) fn projected(
    value: BorrowedPayload<'_>,
    request: &ExecutionRequest<'_, '_>,
) -> Result<OwnerAllocation, Refusal> {
    let mut bytes = OwnerAllocation::default();
    value.fields(request, |field, value| {
        add(
            &mut bytes,
            match field {
                "identity" => identity(value, request)?,
                "cases" => vector::<String>(value, request, |value| text(value, request))?,
                _ => OwnerAllocation::default(),
            },
        )
    })?;
    Ok(bytes)
}
pub(super) fn derived(
    value: BorrowedPayload<'_>,
    request: &ExecutionRequest<'_, '_>,
) -> Result<OwnerAllocation, Refusal> {
    let mut bytes = OwnerAllocation::default();
    value.fields(request, |field, value| {
        add(
            &mut bytes,
            match field {
                "identity" => identity(value, request)?,
                "from" | "to" => domain(value, request)?,
                "nodes" => vector::<contracts::derived_relation::definition::DerivedRelationNode>(
                    value,
                    request,
                    |value| derived_node(value, request),
                )?,
                "laws" => optional(value, |value| laws(value, request))?,
                _ => OwnerAllocation::default(),
            },
        )
    })?;
    Ok(bytes)
}
fn derived_node(
    value: BorrowedPayload<'_>,
    request: &ExecutionRequest<'_, '_>,
) -> Result<OwnerAllocation, Refusal> {
    let mut bytes = OwnerAllocation::default();
    value.fields(request, |variant, value| {
        if variant == "Derived" {
            add(&mut bytes, identity(value, request)?)?;
        }
        if variant == "CarrierLift" {
            value.fields(request, |field, value| {
                add(
                    &mut bytes,
                    match field {
                        "domain" => identity(value, request)?,
                        "case" => text(value, request)?,
                        _ => OwnerAllocation::default(),
                    },
                )
            })?;
        }
        Ok(())
    })?;
    Ok(bytes)
}
fn laws(
    value: BorrowedPayload<'_>,
    request: &ExecutionRequest<'_, '_>,
) -> Result<OwnerAllocation, Refusal> {
    let mut bytes = OwnerAllocation::default();
    value.fields(request, |field, value| {
        if field == "reaches_at_least" {
            add(
                &mut bytes,
                optional(value, |value| {
                    let mut bytes = OwnerAllocation::default();
                    value.fields(request, |field, value| {
                        if field == "target_domains" {
                            add(
                                &mut bytes,
                                vector::<contracts::graph_member::domain::NativeMemberDomain>(
                                    value,
                                    request,
                                    |value| domain(value, request),
                                )?,
                            )?;
                        }
                        Ok(())
                    })?;
                    Ok(bytes)
                })?,
            )?;
        }
        Ok(())
    })?;
    Ok(bytes)
}
pub(super) fn transition(
    value: BorrowedPayload<'_>,
    request: &ExecutionRequest<'_, '_>,
) -> Result<OwnerAllocation, Refusal> {
    let mut bytes = OwnerAllocation::default();
    value.fields(request, |field, value| {
        add(
            &mut bytes,
            match field {
                "source_schema_id" | "target_schema_id" => text(value, request)?,
                "diff_atoms" => {
                    vector::<SchemaDiffAtom>(value, request, |value| diff_atom(value, request))?
                }
                "continuation_descriptor" => continuation(value, request)?,
                "reconciliation_descriptor" => reconciliation(value, request)?,
                _ => OwnerAllocation::default(),
            },
        )
    })?;
    Ok(bytes)
}
pub(super) fn continuation(
    value: BorrowedPayload<'_>,
    request: &ExecutionRequest<'_, '_>,
) -> Result<OwnerAllocation, Refusal> {
    let mut bytes = OwnerAllocation::default();
    value.fields(request, |field, value| {
        if field == "bridge" {
            value.fields(request, |field, value| {
                if field == "changed_strata" {
                    add(
                        &mut bytes,
                        vector::<SchemaStratum>(
                            value,
                            request,
                            |_| Ok(OwnerAllocation::default()),
                        )?,
                    )?;
                }
                Ok(())
            })?;
        }
        Ok(())
    })?;
    Ok(bytes)
}
pub(super) fn reconciliation(
    value: BorrowedPayload<'_>,
    request: &ExecutionRequest<'_, '_>,
) -> Result<OwnerAllocation, Refusal> {
    let mut bytes = OwnerAllocation::default();
    value.fields(request, |field, value| {
        if field == "resulting_lineage" {
            value.fields(request, |field, value| {
                add(
                    &mut bytes,
                    match field {
                        "resulting_schema_id" => text(value, request)?,
                        "parent_schema_ids" => {
                            vector::<SchemaId>(value, request, |value| text(value, request))?
                        }
                        "parent_schema_version_ids" => {
                            vector::<SchemaVersionId>(value, request, |_| {
                                Ok(OwnerAllocation::default())
                            })?
                        }
                        "branch_context" => optional(value, |value| text(value, request))?,
                        _ => OwnerAllocation::default(),
                    },
                )
            })?;
        }
        Ok(())
    })?;
    Ok(bytes)
}
fn diff_atom(
    value: BorrowedPayload<'_>,
    request: &ExecutionRequest<'_, '_>,
) -> Result<OwnerAllocation, Refusal> {
    let mut bytes = OwnerAllocation::default();
    value.fields(request, |field, value| {
        add(
            &mut bytes,
            match field {
                "strata" => {
                    vector::<SchemaStratum>(value, request, |_| Ok(OwnerAllocation::default()))?
                }
                "element" => {
                    let mut bytes = OwnerAllocation::default();
                    value.fields(request, |field, value| {
                        add(
                            &mut bytes,
                            match field {
                                "schema_id" => text(value, request)?,
                                "element_name" => change_text(value, request)?,
                                _ => OwnerAllocation::default(),
                            },
                        )
                    })?;
                    bytes
                }
                "detail" => diff_detail(value, request)?,
                _ => OwnerAllocation::default(),
            },
        )
    })?;
    Ok(bytes)
}
fn diff_detail(
    value: BorrowedPayload<'_>,
    request: &ExecutionRequest<'_, '_>,
) -> Result<OwnerAllocation, Refusal> {
    let mut bytes = OwnerAllocation::default();
    value.fields(request, |_, value| {
        value.fields(request, |field, value| {
            add(
                &mut bytes,
                match field {
                    "field" => text(value, request)?,
                    "default_expression" => optional(value, |value| change_text(value, request))?,
                    "from_type" | "to_type" | "contract_name" | "projection_name" | "detail" => {
                        change_text(value, request)?
                    }
                    "added_variants" => vector::<SchemaChangeText>(value, request, |value| {
                        change_text(value, request)
                    })?,
                    _ => OwnerAllocation::default(),
                },
            )
        })
    })?;
    Ok(bytes)
}

fn change_text(
    value: BorrowedPayload<'_>,
    request: &ExecutionRequest<'_, '_>,
) -> Result<OwnerAllocation, Refusal> {
    let mut bytes = shared_text(value, request)?;
    add(
        &mut bytes,
        SchemaChangeText::control_bytes().ok_or_else(malformed)?,
    )?;
    Ok(bytes)
}
