//! Exact-head survivor probe for one owner-scoped composite index key.
use super::IndexDefinitionReadBinding;
use crate::branch::indexes::data::bounded_entity_field_lookup::BoundedEntityFieldLookupDenialOwnerPort as _;
use crate::branch::indexes::data::{
    BoundedEntityFieldLookupDenial as Error, BoundedEntityFieldLookupDenialKind as Denial,
    DerivedIndexEntries,
};
use crate::contracts::{
    execution::request_stage,
    history::data::coordinates::BranchId,
    identity::data::EntityId,
    indexes::data::{definition::DerivedIndexId, owned_key::OwnedKeyScope},
};
use std::cmp::Ordering;
use std::collections::BTreeSet;
use worth_execution::{ExecutionRequest, MapKernelStop};
use worth_foundational::facade::AspectValue;
use worth_relational_branch::internal_port::branch::root::RelationalBranchRoot;

/// One key under one owner, excluding the candidate's own rows.
pub struct OwnedKeyProbe<'a> {
    pub index_id: DerivedIndexId,
    pub owner: EntityId,
    pub key: &'a AspectValue,
    pub writer: EntityId,
    pub retiring: &'a BTreeSet<EntityId>,
}

impl super::IndexDefinitionCatalog {
    /// Scoped ordering indexes carry the native owner-scoped key declaration.
    pub fn owned_key_scopes(&self) -> impl Iterator<Item = OwnedKeyScope<'_>> {
        self.definitions
            .values()
            .filter_map(|definition| OwnedKeyScope::of(definition))
    }
}

impl IndexDefinitionReadBinding {
    /// O(log children) key comparisons at the pinned generation, then at most
    /// one surviving row plus the candidate's excluded retiring rows.
    pub fn owned_key_has_survivor(
        &self,
        request: &ExecutionRequest<'_, '_>,
        branch: &BranchId,
        root: &RelationalBranchRoot,
        probe: &OwnedKeyProbe<'_>,
    ) -> Result<bool, Error> {
        let deny = |cause| Error::new(cause, probe.index_id);
        let stopped = |stop: MapKernelStop| deny(Denial::Execution(stop.into()));
        let (result, _) = request
            .run_native_with_checkpoint(|context| {
                request_stage::checkpoint(context, 1).map_err(stopped)?;
                let Some(generation) =
                    self.pin_scoped_index(context, branch, root, probe.index_id, |definition| {
                        OwnedKeyScope::of(definition).is_some()
                    })?
                else {
                    return Ok(false);
                };
                let DerivedIndexEntries::RelatedEntityOrdering(entries) = &generation.entries
                else {
                    return Err(deny(Denial::WrongIndexKind));
                };
                let depth = u64::from(usize::BITS - entries.len().leading_zeros()) * 11 + 1;
                request_stage::checkpoint(context, depth).map_err(stopped)?;
                let Some(rows) = entries.get(&probe.owner) else {
                    return Ok(false);
                };
                let exclusion_work =
                    u64::from(usize::BITS - probe.retiring.len().leading_zeros()) * 11 + 1;
                let (mut low, mut high) = (0, rows.len());
                while low < high {
                    let middle = low + (high - low) / 2;
                    let row = rows
                        .get(middle)
                        .ok_or_else(|| deny(Denial::CorruptIndexEntries))?;
                    let width = probe.key.semantic_byte_width() as u64 + 1;
                    request_stage::checkpoint(context, width).map_err(stopped)?;
                    match compare(row, probe.key)
                        .ok_or_else(|| deny(Denial::CorruptIndexEntries))?
                    {
                        Ordering::Less => low = middle + 1,
                        Ordering::Equal | Ordering::Greater => high = middle,
                    }
                }
                while let Some(row) = rows.get(low) {
                    request_stage::checkpoint(context, exclusion_work).map_err(stopped)?;
                    if compare(row, probe.key) != Some(Ordering::Equal) {
                        break;
                    }
                    let holder = row.child_entity_id();
                    if holder != probe.writer && !probe.retiring.contains(&holder) {
                        return Ok(true);
                    }
                    low += 1;
                }
                Ok(false)
            })
            .map_err(|stop| deny(Denial::Execution(stop.into())))?;
        result
    }
}

fn compare(
    row: &crate::contracts::indexes::data::related_entity_ordering::RelatedEntityOrderingEntry,
    key: &AspectValue,
) -> Option<Ordering> {
    match row.ordering_values() {
        [value] => Some(value.value().cmp(key)),
        _ => None,
    }
}
