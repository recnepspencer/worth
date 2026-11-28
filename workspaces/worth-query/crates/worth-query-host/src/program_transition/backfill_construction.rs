//! Pre-allocation quotes for the backfill planner's construction scratch.
use std::alloc::Layout;
use worth_foundational::facade::{
    AspectContract, AspectFieldLocator, AspectKey, AspectShape, AspectValue,
    AuthoritativeRecordAspectState, FieldKey, PortableAspectPatchOperation, StructAspectValue,
};
use worth_query_execution::facade::primary_graph::WorthQueryPrimaryGraphInstallationDenial;
use worth_relational::facade::transactions::{MutationIntent, WorkerIntentBatch};

use super::backfill::AspectDefaultGroup;
use super::backfill_admission::retained_bytes_overflow;

type FieldEntry = (AspectFieldLocator, AspectValue);

pub(super) fn vec_backing_bytes<T>(
    count: usize,
) -> Result<u64, WorthQueryPrimaryGraphInstallationDenial> {
    admitted_bytes(array_bytes::<T>(count))
}

pub(super) fn batch_allocation_bytes(
    name_len: usize,
    intent_count: usize,
) -> Result<u64, WorthQueryPrimaryGraphInstallationDenial> {
    admitted_bytes(
        array_bytes::<MutationIntent>(intent_count).and_then(|bytes| {
            bytes
                .checked_add(name_len)?
                .checked_add(size_of::<WorkerIntentBatch>())
        }),
    )
}

pub(super) fn contract_group_retained_bytes(
    aspect_key: &AspectKey,
    contract: &AspectContract,
    locator_count: usize,
) -> Result<u64, WorthQueryPrimaryGraphInstallationDenial> {
    admitted_bytes(array_bytes::<FieldEntry>(locator_count).and_then(|bytes| {
        bytes
            .checked_add(aspect_key.as_str().len())?
            .checked_add(contract.owned_allocation_capacity_bytes())
    }))
}

pub(super) fn planned_locator_and_value_bytes(
    aspect: &str,
    field: &str,
    value: &AspectValue,
) -> Result<u64, WorthQueryPrimaryGraphInstallationDenial> {
    let quote = || {
        aspect
            .len()
            .checked_add(field.len())?
            .checked_add(size_of::<FieldKey>())?
            .checked_add(value.clone_retained_storage_bytes()?)
    };
    admitted_bytes(quote())
}

/// Peak construction bytes before temporary map and struct staging are dropped.
/// The completed intents replace this quote with their native retained estimates.
pub(super) fn row_construction_bytes(
    state: Option<&AuthoritativeRecordAspectState>,
    groups: &[AspectDefaultGroup],
) -> Result<u64, WorthQueryPrimaryGraphInstallationDenial> {
    admitted_bytes(row_construction_quote(state, groups))
}

fn row_construction_quote(
    state: Option<&AuthoritativeRecordAspectState>,
    groups: &[AspectDefaultGroup],
) -> Option<usize> {
    let mut bytes = 0_usize;
    let mut attachments = 0_usize;
    let mut updates = 0_usize;
    for group in groups {
        if state.is_some_and(|state| state.get(&group.aspect_key).is_some()) {
            updates = updates.checked_add(group.locators.len())?;
            for (locator, value) in &group.locators {
                bytes = bytes
                    .checked_add(locator.owned_allocation_capacity_bytes())?
                    .checked_add(value.clone_retained_storage_bytes()?)?;
            }
        } else {
            attachments = attachments.checked_add(1)?;
            bytes = bytes.checked_add(group.contract.key().as_str().len())?;
            let values = match group.contract.shape() {
                AspectShape::Struct(_) => struct_attachment_quote(
                    group
                        .locators
                        .iter()
                        .map(|(locator, value)| (locator.field_path().fields().first(), value)),
                )?,
                AspectShape::Scalar(_) | AspectShape::Opaque(_) | AspectShape::Reference(_) => {
                    group
                        .locators
                        .iter()
                        .try_fold(0_usize, |bytes, (_, value)| {
                            bytes.checked_add(value.clone_retained_storage_bytes()?)
                        })?
                }
            };
            bytes = bytes.checked_add(values)?;
        }
    }
    // AspectFieldPatch drains the staging map into a boxed entry array.
    bytes
        .checked_add(array_bytes::<PortableAspectPatchOperation>(attachments)?)?
        .checked_add(btree_map_quote::<AspectFieldLocator, AspectValue>(updates)?)?
        .checked_add(array_bytes::<FieldEntry>(updates)?)
}

fn struct_attachment_quote<'a>(
    fields: impl ExactSizeIterator<Item = (Option<&'a FieldKey>, &'a AspectValue)>,
) -> Option<usize> {
    let field_count = fields.len();
    let tree = StructAspectValue::sorted_construction_storage_bytes(field_count)?;
    let staging = array_bytes::<(FieldKey, AspectValue)>(field_count)?;
    fields
        .into_iter()
        .try_fold(tree.checked_add(staging)?, |bytes, (key, value)| {
            bytes
                .checked_add(key.map_or(0, FieldKey::owned_allocation_capacity_bytes))?
                .checked_add(value.clone_retained_storage_bytes()?)
        })
}

/// Conservative staging geometry for std's B = 6 map. Non-root nodes have
/// at least five entries, with up to eleven entries and twelve children.
fn btree_map_quote<K, V>(count: usize) -> Option<usize> {
    if count == 0 {
        return Some(0);
    }
    let pair = size_of::<K>().checked_add(size_of::<V>())?;
    let leaf = pair.checked_mul(11)?.checked_add(64)?;
    if count <= 11 {
        return Some(leaf);
    }
    let internal = leaf.checked_add(12 * size_of::<usize>())?;
    (count / 5).checked_add(2)?.checked_mul(internal)
}

fn array_bytes<T>(count: usize) -> Option<usize> {
    Some(Layout::array::<T>(count).ok()?.size())
}

fn admitted_bytes(quote: Option<usize>) -> Result<u64, WorthQueryPrimaryGraphInstallationDenial> {
    quote
        .and_then(|bytes| u64::try_from(bytes).ok())
        .ok_or_else(retained_bytes_overflow)
}

#[cfg(test)]
#[path = "backfill_memory_tests.rs"]
mod tests;
