use super::super::record_identity_materialization::{
    authoritative_entity_record_for_id_at_version_with_registry,
    authoritative_relation_record_for_id_at_version_with_registry,
};
use std::collections::BTreeSet;

use worth_execution::{MapKernelContext, MapKernelFailure};

use super::super::query_packetization::PacketizedQueryWork;
use super::breadth_first_frontier::BreadthFirstFrontier;
use super::leased_map::{QueryPacketBudget, QueryPacketMemory, QueryReadPacketDenial};
use crate::identity::data::{EntityId, KindId, RelationId, VersionId};
use crate::query::data::{
    PlannedQueryPacket, QueryFragmentCounters, QueryOrderingContract, QueryWorkerFragment,
    TraversalEntityVisitKey, TraversalReductionBasis, TraversalRelationVisitKey,
};
use crate::schema::data::RelationalSchemaRegistry;
use crate::storage::overlay::PartitionAccess;
use crate::storage::partition::{adjacency_queries, AdjacencyDirection};
use crate::visibility::materialization::read_records::projection::ProjectionRecordSource;

type PacketFailure = MapKernelFailure<QueryReadPacketDenial>;
type FrontierEntry = (EntityId, u32, EntityId, Option<RelationId>);

#[derive(Clone, Copy)]
enum Direction {
    Outgoing,
    Incoming,
}

pub fn execute_leased_traversal_fragment(
    execution: &worth_execution::ExecutionRequest<'_, '_>,
    projection: &impl ProjectionRecordSource,
    current_version: crate::identity::data::VersionId,
    state: &(dyn PartitionAccess + Sync),
    exact_basis: Option<&crate::visibility::snapshot_states::ResidentVisibilitySnapshotBasis>,
    registry: &RelationalSchemaRegistry,
    version_id: VersionId,
    packet: &PlannedQueryPacket,
    work: &PacketizedQueryWork,
    ordinal: u64,
    ceiling: &QueryPacketMemory,
    context: &mut MapKernelContext<'_, '_>,
) -> Result<QueryWorkerFragment, PacketFailure> {
    if packet.ordering != QueryOrderingContract::CanonicalTraversalOrder {
        return Err(MapKernelFailure::Domain(
            QueryReadPacketDenial::FragmentUnavailable,
        ));
    }
    let (seeds, kind_scope, direction, max_depth) = match work {
        PacketizedQueryWork::OutgoingNeighborhood {
            seeds,
            relation_kind_scope,
        } => (seeds, relation_kind_scope, Direction::Outgoing, Some(1)),
        PacketizedQueryWork::IncomingNeighborhood {
            seeds,
            relation_kind_scope,
        } => (seeds, relation_kind_scope, Direction::Incoming, Some(1)),
        PacketizedQueryWork::ConnectivityTraversal {
            seeds,
            relation_kind_scope,
            max_depth,
        } => (seeds, relation_kind_scope, Direction::Outgoing, *max_depth),
        _ => {
            return Err(MapKernelFailure::Domain(
                QueryReadPacketDenial::FragmentUnavailable,
            ))
        }
    };
    let mut budget = QueryPacketBudget::new(context, ceiling)?;
    let mut emitted_relations = BTreeSet::new();
    let mut frontier = BreadthFirstFrontier::<FrontierEntry>::new();
    let mut entities = Vec::new();
    let mut relations = Vec::new();
    let mut entity_visit_keys = Vec::new();
    let mut relation_visit_keys = Vec::new();
    let mut touched_partitions = BTreeSet::new();

    for seed in seeds.iter().copied() {
        budget.checkpoint(1)?;
        frontier.enqueue(seed, (seed, 0, seed, None), || {
            budget.claim_scratch(entity_scratch_bytes())
        })?;
    }

    let exact_head = exact_basis.filter(|basis| {
        version_id == current_version
            && basis.projection_root().storage_version() == Some(version_id)
    });

    while let Some((entity_id, depth, root_seed, via_relation)) = frontier.pop() {
        budget.checkpoint(1)?;
        let (entity_record, exact_candidates) = if let Some(exact) = exact_head {
            let Some(lease) = exact
                .demand_record_lazy(
                    execution,
                    entity_id.partition_id,
                    crate::storage::residency::RegionRecordLocus::entity(entity_id),
                )
                .map_err(|cause| {
                    MapKernelFailure::Domain(QueryReadPacketDenial::ReadRequest(cause.into()))
                })?
            else {
                continue;
            };
            let Some(head) = lease.head_view() else {
                continue;
            };
            let Some(record) = head.entity_record(registry, entity_id) else {
                continue;
            };
            let candidates = if max_depth.is_some_and(|limit| depth >= limit) {
                Vec::new()
            } else {
                match direction {
                    Direction::Outgoing => head.outgoing_candidates(entity_id),
                    Direction::Incoming => head.incoming_candidates(entity_id),
                }
                .into_iter()
                .inspect(|_| {
                    execution.record_read_work(worth_execution::ReadWorkKind::AdjacencyEntry)
                })
                .copied()
                .collect()
            };
            (record, Some(candidates))
        } else {
            state
                .demand_full_partition(execution, entity_id.partition_id)
                .map_err(|cause| {
                    MapKernelFailure::Domain(QueryReadPacketDenial::ReadRequest(cause.into()))
                })?;
            execution.record_read_work(worth_execution::ReadWorkKind::RecordProbe);
            budget.check_temporary_record(projection.candidate_entity_bytes_for_id(entity_id))?;
            let Some(record) = authoritative_entity_record_for_id_at_version_with_registry(
                state,
                registry,
                entity_id,
                version_id,
                current_version,
            ) else {
                continue;
            };
            (record, None)
        };
        budget.push_result(
            &mut entity_visit_keys,
            TraversalEntityVisitKey {
                depth,
                root_seed,
                via_relation,
                entity_id,
            },
        )?;
        budget.push_result(&mut entities, entity_record)?;
        if !touched_partitions.contains(&entity_id.partition_id) {
            budget.claim_scratch(partition_scratch_bytes())?;
            touched_partitions.insert(entity_id.partition_id);
        }
        if max_depth.is_some_and(|limit| depth >= limit) {
            continue;
        }

        let adjacency_direction = match direction {
            Direction::Outgoing => AdjacencyDirection::Outgoing,
            Direction::Incoming => AdjacencyDirection::Incoming,
        };
        let candidates: Vec<RelationId> = match exact_candidates {
            Some(candidates) => candidates,
            None => adjacency_queries::relation_candidates_from_state(
                state,
                entity_id,
                adjacency_direction,
            )
            .into_iter()
            .inspect(|_| execution.record_read_work(worth_execution::ReadWorkKind::AdjacencyEntry))
            .copied()
            .collect(),
        };
        for relation_id in candidates.iter().copied() {
            budget.checkpoint(1)?;
            let relation_record = if let Some(exact) = exact_head {
                let Some(lease) = exact
                    .demand_record_lazy(
                        execution,
                        relation_id.partition_id,
                        crate::storage::residency::RegionRecordLocus::relation(relation_id),
                    )
                    .map_err(|cause| {
                        MapKernelFailure::Domain(QueryReadPacketDenial::ReadRequest(cause.into()))
                    })?
                else {
                    continue;
                };
                let Some(head) = lease.head_view() else {
                    continue;
                };
                let Some(record) = head.relation_record(registry, relation_id) else {
                    continue;
                };
                record
            } else {
                state
                    .demand_full_partition(execution, relation_id.partition_id)
                    .map_err(|cause| {
                        MapKernelFailure::Domain(QueryReadPacketDenial::ReadRequest(cause.into()))
                    })?;
                execution.record_read_work(worth_execution::ReadWorkKind::RecordProbe);
                budget.check_temporary_record(
                    projection.candidate_relation_bytes_for_id(relation_id),
                )?;
                let Some(record) = authoritative_relation_record_for_id_at_version_with_registry(
                    state,
                    registry,
                    relation_id,
                    version_id,
                    current_version,
                ) else {
                    continue;
                };
                record
            };
            if !kind_scope
                .as_ref()
                .is_none_or(|kinds| kind_is_in_scope(kinds, relation_record.kind.kind_id))
            {
                continue;
            }
            if !emitted_relations.contains(&relation_id) {
                budget.claim_scratch(relation_scratch_bytes())?;
                emitted_relations.insert(relation_id);
                budget.push_result(
                    &mut relation_visit_keys,
                    TraversalRelationVisitKey {
                        depth,
                        root_seed,
                        relation_id,
                    },
                )?;
                budget.push_cloned_result(&mut relations, &relation_record)?;
            }
            let neighbor = match direction {
                Direction::Outgoing => relation_record.target,
                Direction::Incoming => relation_record.source,
            };
            if !frontier.contains(&neighbor) {
                frontier.enqueue(
                    neighbor,
                    (neighbor, depth + 1, root_seed, Some(relation_id)),
                    || budget.claim_scratch(entity_scratch_bytes()),
                )?;
            }
        }
    }
    Ok(QueryWorkerFragment {
        plan_key: packet.plan_key,
        fragment_key: crate::query::data::deterministic_query_fragment_key(
            packet.plan_key,
            ordinal,
        ),
        ordering: packet.ordering,
        counters: QueryFragmentCounters {
            target_count: seeds.len(),
            authoritative_entity_records_emitted: entities.len(),
            authoritative_relation_records_emitted: relations.len(),
            touched_partitions: touched_partitions.len(),
        },
        entities,
        relations,
        traversal_basis: Some(TraversalReductionBasis {
            entity_visit_keys,
            relation_visit_keys,
        }),
    })
}

fn kind_is_in_scope(kinds: &[KindId], kind: KindId) -> bool {
    kinds.binary_search(&kind).is_ok()
}

fn entity_scratch_bytes() -> u64 {
    (std::mem::size_of::<EntityId>() * 16 + std::mem::size_of::<FrontierEntry>() * 8 + 128) as u64
}

fn relation_scratch_bytes() -> u64 {
    (std::mem::size_of::<RelationId>() * 16 + 128) as u64
}

fn partition_scratch_bytes() -> u64 {
    (std::mem::size_of::<crate::identity::data::PartitionId>() * 16 + 128) as u64
}
