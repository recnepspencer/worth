//! One owner's child by key over the exact selected root.
use super::relation_field_lookup::{borrowed, memory_denial};
use super::{branch, contracts, RelationalPinnedRead};
use branch::indexes::data::DerivedIndexEntries;
use branch::visibility::materialization::read_records::projection::{
    query_locus_projection::authoritative_state_query_locus_value, RelationalAdjacencyDirection,
    RelationalAdjacencyVisit, VisibilityProjectionView,
};
use contracts::{
    execution::{denial_cause::RelationalExecutionDenialCause as Cause, request_stage::checkpoint},
    identity::data::{EntityId, KindId, RelationId},
    indexes::data::{definition::DerivedIndexId, owned_key::OwnedKeyScope},
    storage::data::read_records::RecordLifecycleState,
};
use std::cmp::Ordering;
use worth_execution::{ExecutionRequest, MapKernelContext};
use worth_foundational::facade::{AspectFieldLocator, AspectValue};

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

    /// Index rows compared, or candidate edges read from an applied pin.
    pub const fn examined(self) -> usize {
        self.examined
    }
}

impl<Snapshot> RelationalPinnedRead<Snapshot> {
    /// A committed pin seeks its exact composite generation in O(log children).
    /// An applied pin compares the same key across its own owner adjacency,
    /// including every edit and retraction the candidate carries.
    pub fn lookup_owned_child(
        &self,
        execution: &ExecutionRequest<'_, '_>,
        lookup: RelationalOwnedChildLookup<'_>,
    ) -> Result<RelationalOwnedChildAnswer, Cause> {
        execution
            .run_native_with_checkpoint(|context| {
                checkpoint(context, 1).map_err(Cause::from)?;
                if self.applied_changes.is_some() {
                    let projection = self.project_read();
                    return projected(&projection, execution, lookup, context);
                }
                let answer = self.indexed(lookup, context)?;
                self.instrumentation.count_query_index_path();
                Ok(answer)
            })
            .map_err(Cause::from)?
            .0
    }

    fn indexed(
        &self,
        lookup: RelationalOwnedChildLookup<'_>,
        context: &mut MapKernelContext<'_, '_>,
    ) -> Result<RelationalOwnedChildAnswer, Cause> {
        let unavailable = Cause::EquivalenceContractUnavailable;
        let selected = self.indexes.get(&lookup.index).ok_or(unavailable)?;
        let scope = OwnedKeyScope::of(&selected.definition).ok_or(unavailable)?;
        if scope.relation_kind_id != lookup.relation_kind
            || scope.child_kind_id != lookup.child_kind
            || scope.key_locator != lookup.locator
        {
            return Err(unavailable);
        }
        let generation = selected.generation.as_ref().ok_or(unavailable)?;
        let DerivedIndexEntries::RelatedEntityOrdering(entries) = &generation.entries else {
            return Err(unavailable);
        };
        checkpoint(
            context,
            1 + u64::from(usize::BITS - entries.len().leading_zeros()),
        )
        .map_err(Cause::from)?;
        let mut answer = RelationalOwnedChildAnswer {
            child: None,
            examined: 0,
        };
        let Some(rows) = entries.get(&lookup.owner) else {
            return Ok(answer);
        };
        let width = lookup.key.semantic_byte_width() as u64 / 64 + 1;
        let (mut low, mut high) = (0, rows.len());
        while low < high {
            checkpoint(context, width).map_err(Cause::from)?;
            let middle = low + (high - low) / 2;
            let row = rows.get(middle).ok_or(unavailable)?;
            let [value] = row.ordering_values() else {
                return Err(unavailable);
            };
            answer.examined += 1;
            match value.value().cmp(lookup.key) {
                Ordering::Less => low = middle + 1,
                Ordering::Greater => high = middle,
                // The key is unique under its owner, so one row answers.
                Ordering::Equal => {
                    answer.child = Some(row.child_entity_id());
                    break;
                }
            }
        }
        Ok(answer)
    }
}

fn projected(
    projection: &VisibilityProjectionView,
    execution: &ExecutionRequest<'_, '_>,
    lookup: RelationalOwnedChildLookup<'_>,
    context: &mut MapKernelContext<'_, '_>,
) -> Result<RelationalOwnedChildAnswer, Cause> {
    let mut answer = RelationalOwnedChildAnswer {
        child: None,
        examined: 0,
    };
    let mut scratch = execution
        .reserve_retained_memory_in_stage(context, 0)
        .map_err(Cause::from)?;
    projection.try_visit_adjacency_ids(
        execution,
        lookup.owner,
        lookup.relation_kind,
        RelationalAdjacencyDirection::Incoming,
        |event| {
            match event {
                RelationalAdjacencyVisit::Prepare { work, bytes } => {
                    checkpoint(context, work).map_err(Cause::from)?;
                    if let Some(memory) = scratch.as_mut() {
                        let held = memory
                            .bytes()
                            .checked_add(bytes)
                            .ok_or(Cause::ChargedBytesOverflow)?;
                        memory.resize(held).map_err(memory_denial)?;
                    }
                }
                RelationalAdjacencyVisit::List | RelationalAdjacencyVisit::Acquired => {}
                RelationalAdjacencyVisit::Relation(relation) => {
                    answer.examined += 1;
                    let held = child_holding_key(projection, execution, lookup, relation, context)?;
                    answer.child = answer.child.or(held);
                }
            }
            Ok::<_, Cause>(())
        },
    )??;
    Ok(answer)
}

fn child_holding_key(
    projection: &VisibilityProjectionView,
    execution: &ExecutionRequest<'_, '_>,
    lookup: RelationalOwnedChildLookup<'_>,
    relation: RelationId,
    context: &mut MapKernelContext<'_, '_>,
) -> Result<Option<EntityId>, Cause> {
    let relation_work = projection
        .exact_relation_state_read_work_bound()
        .ok_or(Cause::EquivalenceContractUnavailable)?;
    checkpoint(context, relation_work).map_err(Cause::from)?;
    let child = projection
        .read_exact_relation_state(execution, relation, |edge, _| {
            (edge.kind_id == lookup.relation_kind
                && edge.lifecycle == RecordLifecycleState::Live
                && edge.target == lookup.owner)
                .then_some(edge.source)
        })
        .map_err(borrowed)?
        .flatten();
    let Some(child) = child else {
        return Ok(None);
    };
    let entity_work = projection
        .exact_entity_state_read_work_bound()
        .ok_or(Cause::EquivalenceContractUnavailable)?;
    checkpoint(
        context,
        entity_work.saturating_add(lookup.key.semantic_byte_width() as u64 / 64 + 1),
    )
    .map_err(Cause::from)?;
    let holds = projection
        .read_exact_entity_state(execution, child, |entity, state| {
            entity.kind_id == lookup.child_kind
                && authoritative_state_query_locus_value(state, lookup.locator) == Some(lookup.key)
        })
        .map_err(borrowed)?;
    Ok((holds == Some(true)).then_some(child))
}
