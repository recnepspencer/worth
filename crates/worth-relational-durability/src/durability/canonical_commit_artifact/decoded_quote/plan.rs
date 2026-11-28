//! The concrete intent grammar owns these vectors, keys and field payloads.
use super::*;
use contracts::symbols::data::client_key::ClientKey;
use contracts::transactions::data::aspect_field_patch::AspectFieldPatch;
use contracts::transactions::data::intents::mutation_intent::MutationIntent;
use contracts::transactions::data::primitives::EntityReference;
use worth_relational_contracts::internal_port as contracts;

pub(super) fn quote(
    value: BorrowedPayload<'_>,
    request: &ExecutionRequest<'_, '_>,
) -> Result<OwnerAllocation, Refusal> {
    let mut bytes = OwnerAllocation::default();
    value.fields(request, |field, value| {
        if field == "merged_intents" {
            add(
                &mut bytes,
                vector::<MutationIntent>(value, request, |value| intent(value, request))?,
            )?;
        }
        Ok(())
    })?;
    Ok(bytes)
}
fn intent(
    value: BorrowedPayload<'_>,
    request: &ExecutionRequest<'_, '_>,
) -> Result<OwnerAllocation, Refusal> {
    let mut bytes = OwnerAllocation::default();
    value.fields(request, |family, value| {
        if !matches!(family, "Create" | "Entity" | "Relation" | "Materialization") {
            return Err(malformed());
        }
        value.fields(request, |variant, value| {
            let valid = match family {
                "Create" => matches!(
                    variant,
                    "Entity"
                        | "EntityAspects"
                        | "BulkEntities"
                        | "Relation"
                        | "RelationAspects"
                        | "BulkRelations"
                ),
                "Entity" => matches!(
                    variant,
                    "UpdateFields" | "ApplyAspectPatch" | "Replace" | "Delete" | "Revalidate"
                ),
                "Relation" => matches!(
                    variant,
                    "UpdateEndpoints" | "ApplyAspectPatch" | "Delete" | "Revalidate"
                ),
                "Materialization" => matches!(
                    variant,
                    "SuspendEntity"
                        | "SuspendRelation"
                        | "RematerializeEntity"
                        | "RematerializeRelation"
                ),
                _ => false,
            };
            if !valid {
                return Err(malformed());
            }
            let nested = if family == "Entity" && variant == "UpdateFields" {
                entity_field_authoring(value, request)?
            } else {
                fields(value, request, family != "Materialization")?
            };
            add(&mut bytes, nested)
        })
    })?;
    Ok(bytes)
}
fn entity_field_authoring(
    intent: BorrowedPayload<'_>,
    request: &ExecutionRequest<'_, '_>,
) -> Result<OwnerAllocation, Refusal> {
    use worth_foundational::facade::{AspectFieldLocator, AspectKey};

    let mut bytes = OwnerAllocation::default();
    intent.fields(request, |field, patch| {
        if field != "fields" {
            return Ok(());
        }
        patch.fields(request, |field, value| {
            let nested = match field {
                "field_sets" => super::aspects::field_patch(value, request)?,
                "field_clears" => vector::<AspectFieldLocator>(value, request, |locator| {
                    super::aspects::locator(locator, request)
                })?,
                "aspect_clears" => vector::<AspectKey>(value, request, |key| text(key, request))?,
                "mode" => OwnerAllocation::default(),
                _ => return Err(malformed()),
            };
            add(&mut bytes, nested)
        })
    })?;
    Ok(bytes)
}

fn fields(
    value: BorrowedPayload<'_>,
    request: &ExecutionRequest<'_, '_>,
    reference_endpoints: bool,
) -> Result<OwnerAllocation, Refusal> {
    let mut bytes = OwnerAllocation::default();
    value.fields(request, |field, value| {
        let nested = match field {
            "client_key" => client_key(value, request)?,
            "client_keys" => {
                vector::<ClientKey>(value, request, |value| client_key(value, request))?
            }
            "source" | "target" if reference_endpoints => endpoint(value, request)?,
            "endpoints" => vector::<(EntityReference, EntityReference)>(value, request, |value| {
                let mut bytes = OwnerAllocation::default();
                let count =
                    value.elements(request, |value| add(&mut bytes, endpoint(value, request)?))?;
                if count != 2 {
                    return Err(malformed());
                }
                Ok(bytes)
            })?,
            "fields" => super::aspects::field_patch(value, request)?,
            "field_patches" => vector::<AspectFieldPatch>(value, request, |value| {
                super::aspects::field_patch(value, request)
            })?,
            "aspect_patch" => super::portable_aspects::patch(value, request)?,
            "replacement" => fields(value, request, reference_endpoints)?,
            _ => OwnerAllocation::default(),
        };
        add(&mut bytes, nested)
    })?;
    Ok(bytes)
}
pub(super) fn client_key(
    value: BorrowedPayload<'_>,
    request: &ExecutionRequest<'_, '_>,
) -> Result<OwnerAllocation, Refusal> {
    let mut bytes = OwnerAllocation::default();
    value.fields(request, |variant, value| match variant {
        "Raw" => add(&mut bytes, text(value, request)?),
        "Symbol" => Ok(()),
        _ => Err(malformed()),
    })?;
    Ok(bytes)
}
fn endpoint(
    value: BorrowedPayload<'_>,
    request: &ExecutionRequest<'_, '_>,
) -> Result<OwnerAllocation, Refusal> {
    let mut bytes = OwnerAllocation::default();
    value.fields(request, |variant, value| match variant {
        "Created" => add(&mut bytes, fields(value, request, true)?),
        "Existing" => Ok(()),
        _ => Err(malformed()),
    })?;
    Ok(bytes)
}
