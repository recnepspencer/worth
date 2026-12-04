//! Exact record formats from the Native checkpoint's selected schema carriers.
use contracts::durability::data::recovery_errors::{DurabilityError, RecoveryFailureClass};
use contracts::durability::data::recovery_stop::{account_work, map_stop, RelationalRecoveryStop};
use contracts::schema::data::RelationalSchemaRegistryFieldsPort as _;
use worth_execution::{ExecutionOrderedMap, ExecutionRequest};
use worth_foundational::facade::{
    AspectShape, CanonicalRecordFormat, HomeProgramTransitionSchemaDigest,
};
use worth_foundational::FoundationalBranchTarget;
use worth_relational_contracts::internal_port as contracts;

use crate::durability::data::RelationalCheckpointManifest;

pub(super) fn required_format(
    found: &CanonicalRecordFormat,
    required: &CanonicalRecordFormat,
) -> Option<DurabilityError> {
    (found.record == required.record && found.version != required.version).then(|| {
        DurabilityError::new(
            RecoveryFailureClass::RequiredRecordFormat {
                record: found.record.clone(),
                found: found.version,
                required: required.version,
            },
            format!(
                "retained record {} uses format {}; recovery requires format {}",
                found.record, found.version, required.version,
            ),
        )
    })
}

/// Project only the selected checkpoint's original schema contracts before
/// the Home descriptor can be replaced. This projection carries descriptive facts only.
pub(crate) fn inspect(
    manifest: &RelationalCheckpointManifest,
    required: &[&CanonicalRecordFormat],
    source_schema: Option<HomeProgramTransitionSchemaDigest>,
    request: &ExecutionRequest<'_, '_>,
) -> Result<Option<DurabilityError>, RelationalRecoveryStop> {
    let mut inspected_carriers = ExecutionOrderedMap::default();
    for cell in manifest.branch_cells.iter() {
        account_work(request, 1)?;
        let FoundationalBranchTarget::Basis(selected) = cell.observation.target() else {
            continue;
        };
        account_work(
            request,
            (manifest.roots.len() + manifest.schemas.len()) as u64,
        )?;
        let root = manifest
            .roots
            .iter()
            .find(|root| root.commit_id.0 == selected.selected_commit_id())
            .ok_or_else(|| corrupt("selected checkpoint record schema has no root"))?;
        let schema = manifest
            .schemas
            .iter()
            .find(|schema| schema.carrier_digest() == root.schema_carrier_digest)
            .filter(|schema| schema.schema_root() == *selected.roots().schema_root())
            .ok_or_else(|| {
                corrupt("selected checkpoint record schema disagrees with its branch root")
            })?;
        if source_schema.is_some_and(|expected| schema.schema_root() != expected.bytes()) {
            continue;
        }
        let carrier = schema.carrier_digest();
        if inspected_carriers.contains_key(&carrier) {
            continue;
        }
        inspected_carriers
            .insert_cloned_native_for_request(&carrier, &(), *request)
            .map_err(map_stop)?;
        let (registry, _) = schema
            .readmit_registry()
            .map_err(|detail| corrupt(&detail))?;
        let entities = registry.owner_entity_kinds();
        let relations = registry.owner_relation_kinds();
        let contracts = entities
            .values()
            .flat_map(|kind| &kind.aspect_contract_declarations.aspects)
            .chain(
                relations
                    .values()
                    .flat_map(|kind| &kind.aspect_contract_declarations.aspects),
            );
        for binding in contracts {
            account_work(request, 1)?;
            if let AspectShape::Struct(shape) = binding.contract.shape() {
                for field in shape.fields() {
                    account_work(request, 1)?;
                    if let Some(found) = field.record_format() {
                        account_work(request, required.len() as u64)?;
                        if let Some(error) = unique_requirement(found, required) {
                            return Ok(Some(error));
                        }
                    }
                }
            }
        }
    }
    Ok(None)
}

fn unique_requirement(
    found: &CanonicalRecordFormat,
    required: &[&CanonicalRecordFormat],
) -> Option<DurabilityError> {
    let mut matching = required
        .iter()
        .copied()
        .filter(|format| format.record == found.record);
    let first = matching.next()?;
    if matching.any(|format| format.version != first.version) {
        return None;
    }
    required_format(found, first)
}

fn corrupt(detail: &str) -> RelationalRecoveryStop {
    DurabilityError::new(RecoveryFailureClass::CorruptCheckpoint, detail).into()
}
