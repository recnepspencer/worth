//! One owner's child by key over the exact selected root.
mod applied;

use super::{branch, contracts, RelationalPinnedRead};
use branch::indexes::data::{DerivedIndexEntries, DerivedIndexGeneration};
use contracts::{
    execution::{denial_cause::RelationalExecutionDenialCause as Cause, request_stage::checkpoint},
    identity::data::{EntityId, KindId, RelationId},
    indexes::data::{definition::DerivedIndexId, owned_key::OwnedKeyScope},
};
use worth_execution::{ExecutionRequest, MapKernelContext};
use worth_foundational::facade::{AspectFieldLocator, AspectValue};
use worth_relational_indexes::internal_port::indexes::access::selected_index::PinnedIndexSelection;

/// The installed law and one key under one owner.
#[derive(Clone, Copy, Debug)]
pub struct RelationalOwnedChildLookup<'a> {
    pub index: DerivedIndexId,
    pub relation_kind: KindId,
    pub child_kind: KindId,
    pub locator: &'a AspectFieldLocator,
    pub owner: EntityId,
    pub key: &'a AspectValue,
}

impl RelationalOwnedChildLookup<'_> {
    fn scope(&self) -> OwnedKeyScope<'_> {
        OwnedKeyScope {
            index_id: self.index,
            relation_kind_id: self.relation_kind,
            child_kind_id: self.child_kind,
            key_locator: self.locator,
        }
    }

    fn comparison_work(&self) -> u64 {
        self.key.semantic_byte_width() as u64 / 64 + 1
    }
}

/// The child holding the key, or its proven absence.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct RelationalOwnedChildAnswer {
    child: Option<EntityId>,
    examined: usize,
}

impl RelationalOwnedChildAnswer {
    pub const fn child(self) -> Option<EntityId> {
        self.child
    }

    /// Index row comparisons and, on an applied pin, delta and edge probes.
    pub const fn examined(self) -> usize {
        self.examined
    }
}

impl<Snapshot> RelationalPinnedRead<Snapshot> {
    /// Seeks the exact composite generation in O(log children) row visits.
    /// An applied pin also visits its record delta and probes the outgoing
    /// owning relation of each changed child holding the key.
    pub fn lookup_owned_child(
        &self,
        execution: &ExecutionRequest<'_, '_>,
        lookup: RelationalOwnedChildLookup<'_>,
    ) -> Result<RelationalOwnedChildAnswer, Cause> {
        execution
            .run_native_with_checkpoint(|context| {
                checkpoint(context, 1).map_err(Cause::from)?;
                let mut examined = 0;
                let child = if let Some(changes) = self.applied_changes.as_deref() {
                    self.lookup_applied_owned_child(
                        execution,
                        lookup,
                        changes,
                        context,
                        &mut examined,
                    )?
                } else if let Some(generation) = self.owned_key_generation(lookup)? {
                    seek(generation, lookup, execution, context, &mut examined)?
                        .map(|(child, _)| child)
                } else {
                    None
                };
                self.instrumentation.count_query_index_path();
                Ok(RelationalOwnedChildAnswer { child, examined })
            })
            .map_err(Cause::from)?
            .0
    }

    fn owned_key_generation(
        &self,
        lookup: RelationalOwnedChildLookup<'_>,
    ) -> Result<Option<&DerivedIndexGeneration>, Cause> {
        let unavailable = Cause::EquivalenceContractUnavailable;
        let selected = self.indexes.get(&lookup.index).ok_or(unavailable)?;
        let scope = OwnedKeyScope::of(&selected.definition).ok_or(unavailable)?;
        if scope.relation_kind_id != lookup.relation_kind
            || scope.child_kind_id != lookup.child_kind
            || scope.key_locator != lookup.locator
        {
            return Err(unavailable);
        }
        match &selected.selection {
            PinnedIndexSelection::Materialized(generation) => Ok(Some(generation)),
            PinnedIndexSelection::Empty => Ok(None),
            PinnedIndexSelection::Unavailable => Err(unavailable),
        }
    }
}

fn seek(
    generation: &DerivedIndexGeneration,
    lookup: RelationalOwnedChildLookup<'_>,
    execution: &ExecutionRequest<'_, '_>,
    context: &mut MapKernelContext<'_, '_>,
    examined: &mut usize,
) -> Result<Option<(EntityId, RelationId)>, Cause> {
    let unavailable = Cause::EquivalenceContractUnavailable;
    let DerivedIndexEntries::RelatedEntityOrdering(entries) = &generation.entries else {
        return Err(unavailable);
    };
    checkpoint(
        context,
        1 + u64::from(usize::BITS - entries.len().leading_zeros()),
    )
    .map_err(Cause::from)?;
    execution.record_read_work(worth_execution::ReadWorkKind::IndexEntry);
    let Some(rows) = entries.get(&lookup.owner) else {
        return Ok(None);
    };
    let row = rows.try_find_by(|row| {
        checkpoint(context, lookup.comparison_work()).map_err(Cause::from)?;
        let [value] = row.ordering_values() else {
            return Err(unavailable);
        };
        *examined += 1;
        Ok(value.value().cmp(lookup.key))
    })?;
    Ok(row.map(|row| {
        execution.record_read_work(worth_execution::ReadWorkKind::IndexEntry);
        (row.child_entity_id(), row.relation_id())
    }))
}
