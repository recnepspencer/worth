//! One authored operation per aspect, with disjoint field edits.
use super::*;
use std::collections::{HashMap, HashSet};
use worth_foundational::facade::{AspectKey, AuthoritativeRecordAspectState, FieldKey};

#[derive(Default)]
pub struct EntityAspectOperations {
    slots: HashMap<AspectKey, usize>,
    operations: Vec<AspectOperation>,
    mode: AspectMutationMode,
    has_strict_fields: bool,
}

struct AspectOperation {
    operation: PortableAspectPatchOperation,
    fields: HashSet<FieldKey>,
    last_fragment: usize,
    strict_field_patch: bool,
}

impl EntityAspectOperations {
    pub fn add(
        &mut self,
        fragment: usize,
        mode: AspectMutationMode,
        next: &PortableAspectPatchOperation,
    ) -> Result<(), EntityAspectOverlap> {
        use PortableAspectPatchOperation::PatchFields;
        let key = next.basis().key();
        let strict =
            mode == AspectMutationMode::RequirePresent && matches!(next, PatchFields { .. });
        let fields = field_targets(next)?;
        self.has_strict_fields |= strict;
        if mode == AspectMutationMode::UpsertOptionalOrNoopClear {
            self.mode = mode;
        }
        if let Some(&slot) = self.slots.get(key) {
            let group = &mut self.operations[slot];
            if group.last_fragment == fragment || next.basis() != group.operation.basis() {
                return Err(EntityAspectOverlap);
            }
            let (
                PatchFields {
                    selected_fields: selected,
                    field_sets: sets,
                    field_clears: clears,
                    ..
                },
                PatchFields {
                    selected_fields,
                    field_sets,
                    field_clears,
                    ..
                },
            ) = (&mut group.operation, next)
            else {
                return Err(EntityAspectOverlap);
            };
            if fields.iter().any(|field| group.fields.contains(*field)) {
                return Err(EntityAspectOverlap);
            }
            group.fields.extend(fields.into_iter().cloned());
            selected.extend(selected_fields.iter().cloned());
            sets.extend(field_sets.iter().cloned());
            clears.extend(field_clears.iter().cloned());
            group.last_fragment = fragment;
            group.strict_field_patch |= strict;
        } else {
            self.slots.insert(key.clone(), self.operations.len());
            self.operations.push(AspectOperation {
                operation: next.clone(),
                fields: fields.into_iter().cloned().collect(),
                last_fragment: fragment,
                strict_field_patch: strict,
            });
        }
        Ok(())
    }

    pub(super) fn is_empty(&self) -> bool {
        self.operations.is_empty()
    }

    pub(super) fn has_mixed_presence_policy(&self) -> bool {
        self.mode == AspectMutationMode::UpsertOptionalOrNoopClear && self.has_strict_fields
    }

    pub(super) fn strict_missing(
        &self,
        current: Option<&AuthoritativeRecordAspectState>,
    ) -> Option<&AspectKey> {
        self.operations
            .iter()
            .filter(|group| group.strict_field_patch)
            .map(|group| group.operation.basis().key())
            .find(|key| current.and_then(|state| state.get(key)).is_none())
    }

    pub fn into_intent(self, entity_id: EntityId) -> ApplyEntityAspectPatchIntent {
        ApplyEntityAspectPatchIntent {
            entity_id,
            aspect_patch: PortableRecordAspectPatch::new(
                self.operations.into_iter().map(|group| group.operation),
            ),
            mode: self.mode,
        }
    }
}

#[derive(Debug)]
pub struct EntityAspectOverlap;

fn field_targets(
    operation: &PortableAspectPatchOperation,
) -> Result<HashSet<&FieldKey>, EntityAspectOverlap> {
    let PortableAspectPatchOperation::PatchFields {
        selected_fields,
        field_sets,
        field_clears,
        ..
    } = operation
    else {
        return Ok(HashSet::new());
    };
    let selected: HashSet<_> = selected_fields.iter().collect();
    let mut fields = HashSet::new();
    for field in field_sets.iter().map(|set| set.field()).chain(field_clears) {
        if !selected.contains(field) || !fields.insert(field) {
            return Err(EntityAspectOverlap);
        }
    }
    if fields.is_empty() {
        return Err(EntityAspectOverlap);
    }
    Ok(fields)
}
