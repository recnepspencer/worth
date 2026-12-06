//! One exhausted FIFO, with canonical output independent of seed order.
use std::collections::{BTreeMap, BTreeSet};

use worth_execution::{ExecutionRequest, MapKernelContext};
use worth_foundational::facade::RelationDirection;

use super::super::breadth_first_frontier::BreadthFirstFrontier;
use super::{
    memory, PinnedStructuralWalk, PinnedStructuralWalkDenialKind as Denial,
    PinnedStructuralWalkLimit, PinnedStructuralWalkReads, PinnedStructuralWalkScope,
    PinnedStructuralWalkVisit,
};
use crate::execution::RelationalExecutionDenialCause as Cause;
use crate::identity::data::{EntityId, RelationId};
use crate::storage::data::RecordLifecycleState;
use crate::visibility::materialization::read_records::projection::{
    RelationalAdjacencyDirection, RelationalAdjacencyVisit, RelationalEntityMetadata,
    RelationalRelationMetadata, VisibilityProjectionView,
};

pub(super) enum WalkStop {
    Denied(Denial),
    BudgetExhausted(PinnedStructuralWalkLimit),
}

impl From<Denial> for WalkStop {
    fn from(denial: Denial) -> Self {
        Self::Denied(denial)
    }
}

impl From<Cause> for WalkStop {
    fn from(cause: Cause) -> Self {
        Self::Denied(cause.into())
    }
}

pub(super) fn execute(
    projection: &VisibilityProjectionView,
    execution: &ExecutionRequest<'_, '_>,
    scope: &PinnedStructuralWalkScope<'_>,
    context: &mut MapKernelContext<'_, '_>,
    reads: &mut PinnedStructuralWalkReads,
    work: &mut usize,
    unavailable: &mut Option<EntityId>,
    runtime_identity: u64,
    mut memory: memory::WalkMemory,
) -> Result<PinnedStructuralWalk, WalkStop> {
    let mut frontier = BreadthFirstFrontier::new();
    let mut visits = BTreeMap::new();
    let mut relations = BTreeMap::new();
    let mut roots = BTreeSet::new();
    for root in scope.roots.iter() {
        checkpoint(context, scope, work, 1)?;
        if scope.endpoint_filter.is_some_and(|contains| !contains(root)) {
            continue;
        }
        if !roots.contains(&root) {
            if scope
                .budget
                .is_some_and(|budget| roots.len() >= budget.maximum_nodes)
            {
                return Err(WalkStop::BudgetExhausted(PinnedStructuralWalkLimit::Nodes));
            }
            memory.claim_scratch(memory::tree_entry::<EntityId, ()>()?)?;
            roots.insert(root);
        }
    }
    let root_count = roots.len();
    for root in roots {
        checkpoint(context, scope, work, 1)?;
        discover(
            projection,
            execution,
            scope,
            root,
            0,
            root,
            &mut frontier,
            context,
            reads,
            work,
            unavailable,
            &mut memory,
        )?;
    }
    while let Some((entity, distance, root)) = frontier.pop() {
        checkpoint(context, scope, work, 1)?;
        memory.claim_scratch(memory::tree_entry::<
            (usize, EntityId),
            PinnedStructuralWalkVisit,
        >()?)?;
        visits.insert(
            (distance, entity.entity_id),
            PinnedStructuralWalkVisit {
                entity,
                distance,
                root,
            },
        );
        let direction = match scope.direction {
            RelationDirection::Forward => RelationalAdjacencyDirection::Outgoing,
            RelationDirection::Reverse => RelationalAdjacencyDirection::Incoming,
        };
        projection.try_visit_adjacency_ids(
            execution,
            entity.entity_id,
            scope.relation_kind,
            direction,
            |event| {
                match event {
                    RelationalAdjacencyVisit::Prepare { work: units, bytes } => {
                        checkpoint(context, scope, work, units)?;
                        memory.temporary(bytes)?;
                    }
                    RelationalAdjacencyVisit::List => {
                        checkpoint(context, scope, work, 1)?;
                    }
                    RelationalAdjacencyVisit::Acquired => {
                        increment(&mut reads.adjacency_lists)?;
                        #[cfg(test)]
                        observe(
                            scope,
                            super::PinnedWalkEventForTest::Adjacency(entity.entity_id),
                        );
                    }
                    RelationalAdjacencyVisit::Relation(id) => {
                        checkpoint(
                            context,
                            scope,
                            work,
                            projection
                                .exact_relation_metadata_read_work_bound()
                                .ok_or(Denial::EndpointUnavailable)?,
                        )?;
                        let record = projection
                            .read_exact_relation_metadata(execution, id)
                            .map_err(borrowed_read_denial)?;
                        if scope.endpoint_filter.is_none() && record.is_some() {
                            increment(&mut reads.relation_records)?;
                            #[cfg(test)]
                            observe(scope, super::PinnedWalkEventForTest::Relation(id));
                        }
                        checkpoint(context, scope, work, 0)?;
                        let Some(record) = record else {
                            return Ok(());
                        };
                        if record.lifecycle != RecordLifecycleState::Live
                            || record.kind_id != scope.relation_kind
                        {
                            return Ok(());
                        }
                        let (anchor, neighbor) = match scope.direction {
                            RelationDirection::Forward => (record.source, record.target),
                            RelationDirection::Reverse => (record.target, record.source),
                        };
                        if anchor != entity.entity_id {
                            return Err(Denial::EndpointUnavailable.into());
                        }
                        if let Some(contains) = scope.endpoint_filter {
                            if !contains(neighbor) {
                                return Ok(());
                            }
                            increment(&mut reads.relation_records)?;
                            #[cfg(test)]
                            observe(scope, super::PinnedWalkEventForTest::Relation(id));
                        }
                        // Emit physical self/back/diamond edges even if discovery deduplicates.
                        if let std::collections::btree_map::Entry::Vacant(entry) =
                            relations.entry(record.relation_id)
                        {
                            memory.claim_scratch(memory::tree_entry::<
                                RelationId,
                                RelationalRelationMetadata,
                            >()?)?;
                            entry.insert(record);
                        }
                        if !frontier.contains(&neighbor) {
                            if scope
                                .budget
                                .is_some_and(|budget| distance >= budget.maximum_depth)
                            {
                                return Err(WalkStop::BudgetExhausted(
                                    PinnedStructuralWalkLimit::Depth,
                                ));
                            }
                            let next = distance.checked_add(1).ok_or(Denial::DistanceOverflow)?;
                            discover(
                                projection,
                                execution,
                                scope,
                                neighbor,
                                next,
                                root,
                                &mut frontier,
                                context,
                                reads,
                                work,
                                unavailable,
                                &mut memory,
                            )?;
                        }
                    }
                }
                Ok::<_, WalkStop>(())
            },
        )??;
        memory.release_temporary()?;
    }
    let bytes = memory::vector_bytes::<PinnedStructuralWalkVisit>(visits.len())?
        .checked_add(memory::vector_bytes::<RelationalRelationMetadata>(
            relations.len(),
        )?)
        .ok_or(Cause::ChargedBytesOverflow)?;
    memory.result(bytes)?;
    let mut ordered_visits = Vec::new();
    let mut ordered_relations = Vec::new();
    ordered_visits
        .try_reserve_exact(visits.len())
        .map_err(|_| Cause::AllocationFailed)?;
    ordered_relations
        .try_reserve_exact(relations.len())
        .map_err(|_| Cause::AllocationFailed)?;
    for visit in visits.into_values() {
        checkpoint(context, scope, work, 1)?;
        ordered_visits.push(visit);
    }
    for relation in relations.into_values() {
        checkpoint(context, scope, work, 1)?;
        ordered_relations.push(relation);
    }
    Ok(PinnedStructuralWalk {
        runtime_identity,
        entity_kind: scope.entity_kind,
        relation_kind: scope.relation_kind,
        direction: scope.direction,
        root_count,
        visits: ordered_visits,
        relations: ordered_relations,
        reads: *reads,
        work: *work,
        _retention: memory.take_result(),
    })
}

fn discover(
    projection: &VisibilityProjectionView,
    execution: &ExecutionRequest<'_, '_>,
    scope: &PinnedStructuralWalkScope<'_>,
    id: EntityId,
    distance: usize,
    root: EntityId,
    frontier: &mut BreadthFirstFrontier<(RelationalEntityMetadata, usize, EntityId)>,
    context: &mut MapKernelContext<'_, '_>,
    reads: &mut PinnedStructuralWalkReads,
    work: &mut usize,
    unavailable: &mut Option<EntityId>,
    memory: &mut memory::WalkMemory,
) -> Result<(), WalkStop> {
    if frontier.contains(&id) {
        return Ok(());
    }
    if scope
        .budget
        .is_some_and(|budget| frontier.discovered_count() >= budget.maximum_nodes)
    {
        return Err(WalkStop::BudgetExhausted(PinnedStructuralWalkLimit::Nodes));
    }
    checkpoint(
        context,
        scope,
        work,
        projection
            .exact_entity_state_read_work_bound()
            .ok_or(Denial::EndpointUnavailable)?,
    )?;
    let entity = projection
        .read_exact_entity_state(execution, id, |metadata, _| metadata)
        .map_err(borrowed_read_denial)?;
    if entity.is_some() {
        increment(&mut reads.entity_records)?;
        #[cfg(test)]
        observe(scope, super::PinnedWalkEventForTest::Entity(id));
    }
    checkpoint(context, scope, work, 0)?;
    // The refusal names the record: its caller may know why it is gone.
    let Some(entity) = entity else {
        *unavailable = Some(id);
        return Err(Denial::EndpointUnavailable.into());
    };
    if entity.kind_id != scope.entity_kind {
        return Err(Denial::WrongEntityKind.into());
    }
    if entity.lifecycle != RecordLifecycleState::Live {
        *unavailable = Some(id);
        return Err(Denial::EndpointUnavailable.into());
    }
    frontier.enqueue(entity.entity_id, (entity, distance, root), || {
        let queue = memory::vector_bytes::<(RelationalEntityMetadata, usize, EntityId)>(8)?;
        memory.claim_scratch(
            memory::tree_entry::<EntityId, ()>()?
                .checked_add(queue)
                .ok_or(Cause::ChargedBytesOverflow)?,
        )
    })?;
    Ok(())
}

pub(super) fn checkpoint(
    context: &mut MapKernelContext<'_, '_>,
    scope: &PinnedStructuralWalkScope<'_>,
    work: &mut usize,
    units: u64,
) -> Result<(), Denial> {
    let admitted = if context.has_accounting() {
        context.checkpoint(units)
    } else {
        context.poll()
    };
    admitted.map_err(crate::execution::denial::kernel_stop)?;
    if let Some(control) = scope.control {
        control()?;
    }
    let units = usize::try_from(units).map_err(|_| Cause::WorkCounterOverflow)?;
    let next = work.checked_add(units).ok_or(Cause::WorkCounterOverflow)?;
    if scope.maximum_work.is_some_and(|limit| next > limit) {
        return Err(Denial::WorkLimitExceeded);
    }
    *work = next;
    Ok(())
}

fn increment(counter: &mut usize) -> Result<(), Denial> {
    *counter = counter.checked_add(1).ok_or(Cause::WorkCounterOverflow)?;
    Ok(())
}

#[cfg(test)]
fn observe(scope: &PinnedStructuralWalkScope<'_>, event: super::PinnedWalkEventForTest) {
    if let Some(observer) = scope.observer {
        observer(event);
    }
}

fn borrowed_read_denial(
    denial: crate::visibility::materialization::read_records::projection::RelationalBorrowedRecordReadDenial,
) -> Denial {
    use crate::visibility::materialization::read_records::projection::RelationalBorrowedRecordReadDenial as Read;
    match denial {
        Read::Execution(cause) => Denial::Read(cause),
        Read::ExactBasisRequired => Denial::EndpointUnavailable,
    }
}
