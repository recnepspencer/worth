//! Project exact ciphertext from each applied creation into its canonical command.

use std::collections::BTreeMap;

use super::contracts;
use contracts::publication::bundle::publication_status::PublicationStage;
use contracts::publication::data::publication_error::PublicationError;
use contracts::publication::patch::data::published_authoritative_patch::PublishedAuthoritativePatch;
use contracts::publication::patch::data::record_structural_change::RecordStructuralChange;
use contracts::transactions::data::aspect_field_patch::AspectFieldPatch;
use contracts::transactions::data::intents::mutation_intent::{CreateIntent, MutationIntent};
use contracts::transactions::data::outcomes::created_entity_bindings::CommitCreatedEntityBindings;
use contracts::transactions::data::outcomes::plan_artifacts::MergedCommitPlan;
use contracts::transactions::data::outcomes::transaction_commit_error::TransactionCommitError;
use contracts::transactions::data::primitives::RecordRef;
use worth_foundational::facade::{AspectFieldLocator, AspectValue};
use worth_relational_mutation::internal_port::authority::mutation::canonical_deltas::patch_fragments::FoundationalPatchFragment;

pub(super) fn publication_commands(
    commands: &MergedCommitPlan,
    created: &CommitCreatedEntityBindings,
    fragments: &[FoundationalPatchFragment],
) -> Result<MergedCommitPlan, TransactionCommitError> {
    let mut commands = commands.clone();
    let mut pending_creations = BTreeMap::new();
    for intent in &mut commands.merged_intents {
        let MutationIntent::Create(CreateIntent::Entity(spec)) = intent else {
            continue;
        };
        if spec.fields.secret_fields().is_none() {
            continue;
        }
        let entity = created
            .resolve_parts(spec.partition_id, spec.kind_id, &spec.client_key)
            .ok_or_else(missing_sealed_creation)?;
        if pending_creations.insert(entity, &mut spec.fields).is_some() {
            return Err(missing_sealed_creation());
        }
    }

    // Only the creation fragment has the original sealed fields before later edits.
    for fragment in fragments {
        if pending_creations.is_empty() {
            break;
        }
        if fragment.structural_change != RecordStructuralChange::Created {
            continue;
        }
        let RecordRef::Entity(entity) = fragment.target else {
            continue;
        };
        if let Some(fields) = pending_creations.remove(&entity) {
            *fields = sealed_fields(fields, &fragment.authoritative_patch)?;
        }
    }
    if !pending_creations.is_empty() {
        return Err(missing_sealed_creation());
    }
    Ok(commands)
}

fn sealed_fields(
    fields: &AspectFieldPatch,
    creation: &PublishedAuthoritativePatch,
) -> Result<AspectFieldPatch, TransactionCommitError> {
    let pending = fields.secret_fields().ok_or_else(missing_sealed_creation)?;
    let mut sealed: BTreeMap<_, _> = fields
        .iter()
        .map(|(locator, value)| (locator.clone(), value.clone()))
        .collect();
    for locator in pending.keys() {
        let value = sealed_field(creation, locator).ok_or_else(missing_sealed_creation)?;
        if sealed.insert(locator.clone(), value.clone()).is_some() {
            return Err(missing_sealed_creation());
        }
    }
    Ok(AspectFieldPatch::new(sealed))
}

fn sealed_field<'a>(
    creation: &'a PublishedAuthoritativePatch,
    locator: &'a AspectFieldLocator,
) -> Option<&'a AspectValue> {
    let [field] = locator.field_path().fields() else {
        return None;
    };
    let aspect = locator.aspect().aspect_key();
    let value = creation
        .struct_set_for(aspect)
        .and_then(|record| record.get(field))
        .or_else(|| {
            creation
                .field_sets_for(aspect)
                .find(|entry| &entry.field == field)
                .map(|entry| &entry.value)
        });
    value.filter(|value| matches!(value, AspectValue::InlineBytes(_)))
}

fn missing_sealed_creation() -> TransactionCommitError {
    TransactionCommitError::publication(PublicationError::new(
        PublicationStage::BundleAssembly,
        "secret creation has no matching sealed fields in its applied fragment",
    ))
}
