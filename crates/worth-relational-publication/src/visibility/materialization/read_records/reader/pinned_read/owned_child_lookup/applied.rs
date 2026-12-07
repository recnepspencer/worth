//! One owned-key point over the applied record delta and its exact predecessor.
use super::super::candidate::AppliedReadChanges;
use super::super::{
    branch, contracts,
    relation_field_lookup::{borrowed, memory_denial},
};
use super::{seek, Cause, EntityId, RelationalOwnedChildLookup, RelationalPinnedRead};
use branch::visibility::materialization::read_records::projection::{
    pinned::PinnedProjectionSource, query_locus_projection::authoritative_state_query_locus_value,
    RelationalAdjacencyDirection, RelationalAdjacencyVisit, VisibilityProjectionView,
};
use contracts::{
    execution::request_stage::checkpoint, identity::data::RelationId,
    storage::data::read_records::RecordLifecycleState, transactions::data::primitives::RecordRef,
};
use worth_execution::{ExecutionRequest, MapKernelContext};
use worth_relational_branch::internal_port::branch::root_snapshot_custody::VisibilityProjectionViewOwnerPort as _;

impl<Snapshot> RelationalPinnedRead<Snapshot> {
    pub(super) fn lookup_applied_owned_child(
        &self,
        execution: &ExecutionRequest<'_, '_>,
        lookup: RelationalOwnedChildLookup<'_>,
        changes: &AppliedReadChanges,
        context: &mut MapKernelContext<'_, '_>,
        examined: &mut usize,
    ) -> Result<Option<EntityId>, Cause> {
        let generation = changes
            .owned_key_predecessor
            .generation(context, lookup.scope())?;
        // Journal probes include deleted and unrelated records. Only the
        // resulting owned-key fact is an observation of the coupled chain.
        let projection = VisibilityProjectionView::from_pinned(PinnedProjectionSource {
            coupled_availability: None,
            ..self.into()
        });
        let overlay = AppliedOwnedKeyPoint {
            projection,
            execution,
            lookup,
        };
        let mut holder = None;
        for records in changes.fields.changed_records() {
            checkpoint(context, 1).map_err(Cause::from)?;
            for record in records {
                execution.record_read_work(worth_execution::ReadWorkKind::ScanEntry);
                probe(context, examined)?;
                add_holder(
                    &mut holder,
                    overlay.changed_holder(record, context, examined)?,
                )?;
            }
        }
        if let Some(generation) = generation
            && let Some((child, relation)) =
                seek(&generation, lookup, execution, context, examined)?
            && holder != Some(child)
        {
            let surviving = if shadows(changes, child, relation, execution, context, examined)? {
                // A low-level Relational definition can allow more than one
                // edge from a child. A removed index row then only shadows
                // that edge; resolve the child's final ownership.
                probe(context, examined)?;
                overlay.changed_holder(RecordRef::Entity(child), context, examined)?
            } else {
                Some(child)
            };
            add_holder(&mut holder, surviving)?;
        }
        Ok(holder)
    }
}

struct AppliedOwnedKeyPoint<'pin, 'request, 'scope, 'policy> {
    projection: VisibilityProjectionView,
    execution: &'request ExecutionRequest<'scope, 'policy>,
    lookup: RelationalOwnedChildLookup<'pin>,
}

impl AppliedOwnedKeyPoint<'_, '_, '_, '_> {
    fn changed_holder(
        &self,
        record: RecordRef,
        context: &mut MapKernelContext<'_, '_>,
        examined: &mut usize,
    ) -> Result<Option<EntityId>, Cause> {
        match record {
            RecordRef::Entity(child) => {
                if self.has_key(child, context)?
                    && self.belongs_to_owner(child, context, examined)?
                {
                    return Ok(Some(child));
                }
            }
            RecordRef::Relation(relation) => {
                if let Some(child) = self.linked_child(relation, context)?
                    && self.has_key(child, context)?
                {
                    return Ok(Some(child));
                }
            }
        }
        Ok(None)
    }

    fn has_key(
        &self,
        child: EntityId,
        context: &mut MapKernelContext<'_, '_>,
    ) -> Result<bool, Cause> {
        let work = self
            .projection
            .exact_entity_state_read_work_bound()
            .ok_or(Cause::EquivalenceContractUnavailable)?;
        checkpoint(context, work.saturating_add(self.lookup.comparison_work()))
            .map_err(Cause::from)?;
        let holds = self
            .projection
            .read_exact_entity_state(self.execution, child, |entity, state| {
                entity.kind_id == self.lookup.child_kind
                    && authoritative_state_query_locus_value(state, self.lookup.locator)
                        == Some(self.lookup.key)
            })
            .map_err(borrowed)?;
        Ok(holds == Some(true))
    }

    fn linked_child(
        &self,
        relation: RelationId,
        context: &mut MapKernelContext<'_, '_>,
    ) -> Result<Option<EntityId>, Cause> {
        let work = self
            .projection
            .exact_relation_state_read_work_bound()
            .ok_or(Cause::EquivalenceContractUnavailable)?;
        checkpoint(context, work).map_err(Cause::from)?;
        Ok(self
            .projection
            .read_exact_relation_state(self.execution, relation, |edge, _| {
                (edge.kind_id == self.lookup.relation_kind
                    && edge.lifecycle == RecordLifecycleState::Live
                    && edge.target == self.lookup.owner)
                    .then_some(edge.source)
            })
            .map_err(borrowed)?
            .flatten())
    }

    fn belongs_to_owner(
        &self,
        child: EntityId,
        context: &mut MapKernelContext<'_, '_>,
        examined: &mut usize,
    ) -> Result<bool, Cause> {
        let mut belongs = false;
        let mut scratch = self
            .execution
            .reserve_retained_memory_in_stage(context, 0)
            .map_err(Cause::from)?;
        // For an admitted owned relation this outgoing kind bucket has at
        // most one edge, independent of the owner's incoming degree.
        self.projection.try_visit_adjacency_ids(
            self.execution,
            child,
            self.lookup.relation_kind,
            RelationalAdjacencyDirection::Outgoing,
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
                    RelationalAdjacencyVisit::Relation(relation) => {
                        probe(context, examined)?;
                        belongs |= self.linked_child(relation, context)? == Some(child);
                    }
                    RelationalAdjacencyVisit::List | RelationalAdjacencyVisit::Acquired => {}
                }
                Ok::<_, Cause>(())
            },
        )??;
        Ok(belongs)
    }
}

fn shadows(
    changes: &AppliedReadChanges,
    child: EntityId,
    relation: RelationId,
    execution: &ExecutionRequest<'_, '_>,
    context: &mut MapKernelContext<'_, '_>,
    examined: &mut usize,
) -> Result<bool, Cause> {
    for records in changes.fields.changed_records() {
        checkpoint(context, 1).map_err(Cause::from)?;
        for record in records {
            execution.record_read_work(worth_execution::ReadWorkKind::ScanEntry);
            probe(context, examined)?;
            if record == RecordRef::Entity(child) || record == RecordRef::Relation(relation) {
                return Ok(true);
            }
        }
    }
    Ok(false)
}

fn add_holder(holder: &mut Option<EntityId>, found: Option<EntityId>) -> Result<(), Cause> {
    if let Some(found) = found {
        if holder.is_some_and(|held| held != found) {
            // No unique owned-key fact can escape an ambiguous image. Native
            // candidate admission reports the typed OwnedKeyCollision.
            return Err(Cause::EquivalenceContractUnavailable);
        }
        *holder = Some(found);
    }
    Ok(())
}

fn probe(context: &mut MapKernelContext<'_, '_>, examined: &mut usize) -> Result<(), Cause> {
    checkpoint(context, 1).map_err(Cause::from)?;
    *examined += 1;
    Ok(())
}
