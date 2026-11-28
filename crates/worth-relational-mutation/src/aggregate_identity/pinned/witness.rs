//! Collect selected-image facts at the traversal's existing acquisition sites.
use super::super::{funding::AggregateWork, retention_extent as extent};
use super::*;
use crate::contracts::identity::data::primitives::VersionId;
use crate::validation::engine::state_view::VisibleEntityMetadata;
use std::collections::BTreeMap;
use std::mem::size_of;
use worth_relational_storage::internal_port::storage::partition::AdjacencyDirection;

pub use crate::contracts::aggregate_identity::pinned_witness::{
    AdjacencyRevision, EntityRevision, PinnedAggregateReadOptions, PinnedAggregateTouchedWitness,
    RelationEdgeStep, RelationalAdjacencyDirection as Direction,
};

type AdjacencyKey = (EntityId, Direction, KindId);

pub(in crate::internal_port::aggregate_identity) struct Capture {
    pub(super) options: PinnedAggregateReadOptions,
    edges: Vec<RelationEdgeStep>,
    entities: BTreeMap<EntityId, EntityRevision>,
    adjacencies: BTreeMap<AdjacencyKey, Option<VersionId>>,
}

impl Capture {
    pub(super) fn new(options: PinnedAggregateReadOptions) -> Option<Self> {
        (options.include_successor_walk_edges || options.include_touched_revision_witness).then(
            || Self {
                options,
                edges: Vec::new(),
                entities: BTreeMap::new(),
                adjacencies: BTreeMap::new(),
            },
        )
    }

    pub(super) fn finish(
        mut self,
        selected: &NativeMemberKey,
        members: &std::collections::BTreeSet<NativeMemberKey>,
        work: &mut AggregateWork<'_, '_, '_, '_>,
    ) -> BuildResult<PinnedAggregateTouchedWitness> {
        if !self.edges.is_empty() {
            if self.edges.len() != members.len() {
                return work.invalid(PlanDenial::InvalidPermutation);
            }
            let mut anchor_index = None;
            for (index, edge) in self.edges.iter().enumerate() {
                let (source, target) = ends(edge);
                let (next, _) = ends(&self.edges[(index + 1) % self.edges.len()]);
                super::super::membership::key_lookup(&source, members.len(), work)?;
                if target != next || !members.contains(&source) {
                    return work.invalid(PlanDenial::InvalidPermutation);
                }
                if members.first() == Some(&source) {
                    anchor_index = Some(index);
                }
            }
            if ends(&self.edges[0]).0 != *selected {
                return work.invalid(PlanDenial::InvalidPermutation);
            }
            let index =
                anchor_index.ok_or(MapKernelFailure::Domain(PlanDenial::InvalidPermutation))?;
            work.checkpoint(self.edges.len() as u64)?;
            self.edges.rotate_left(index);
        }
        let touched_entities = collect(self.entities.into_iter(), work)?;
        let touched_adjacencies = collect(
            self.adjacencies
                .into_iter()
                .map(|((entity, direction, relation_kind), revision)| {
                    (
                        entity,
                        direction,
                        AdjacencyRevision {
                            relation_kind,
                            revision,
                        },
                    )
                }),
            work,
        )?;
        Ok(PinnedAggregateTouchedWitness {
            ordered_walk_edges: self.edges,
            touched_entities,
            touched_adjacencies,
        })
    }
}

fn ends(edge: &RelationEdgeStep) -> (NativeMemberKey, NativeMemberKey) {
    match edge {
        RelationEdgeStep::Stored(edge) => (edge.source.into(), edge.target.into()),
        RelationEdgeStep::Derived { source, target } => (source.clone(), target.clone()),
    }
}

fn collect<T>(
    values: impl ExactSizeIterator<Item = T>,
    work: &mut AggregateWork<'_, '_, '_, '_>,
) -> BuildResult<Vec<T>> {
    work.retain(
        (values.len() as u64)
            .checked_mul(size_of::<T>() as u64)
            .ok_or(MapKernelFailure::ResultCapacityExceeded)?,
    )?;
    let mut result = Vec::new();
    result
        .try_reserve_exact(values.len())
        .map_err(|_| MapKernelFailure::Domain(PlanDenial::Execution(Cause::AllocationFailed)))?;
    for value in values {
        work.checkpoint(1)?;
        result.push(value);
    }
    Ok(result)
}

impl AggregateWork<'_, '_, '_, '_> {
    pub(in crate::internal_port::aggregate_identity) fn wants_successors(&self) -> bool {
        self.witness
            .as_ref()
            .is_some_and(|w| w.options.include_successor_walk_edges)
    }

    pub(in crate::internal_port::aggregate_identity) fn successor(
        &mut self,
        edge: RelationEdgeStep,
    ) -> BuildResult<()> {
        self.retain(extent::vector_entry::<RelationEdgeStep>())?;
        let edges = &mut self
            .witness
            .as_mut()
            .expect("successor capture requested")
            .edges;
        edges.try_reserve(1).map_err(|_| {
            MapKernelFailure::Domain(PlanDenial::Execution(Cause::AllocationFailed))
        })?;
        edges.push(edge);
        Ok(())
    }

    pub(in crate::internal_port::aggregate_identity) fn witness_entity(
        &mut self,
        metadata: &VisibleEntityMetadata,
    ) -> BuildResult<()> {
        let Some(witness) = &self.witness else {
            return Ok(());
        };
        if !witness.options.include_touched_revision_witness {
            return Ok(());
        }
        let id = metadata.entity_id;
        self.checkpoint(1 + u64::from((witness.entities.len() + 1).ilog2()))?;
        if !self.witness.as_ref().unwrap().entities.contains_key(&id) {
            self.retain(extent::tree_entry::<EntityId, EntityRevision>())?;
            self.witness.as_mut().unwrap().entities.insert(
                id,
                EntityRevision {
                    kind: metadata.kind_id,
                    effective_at: metadata.revision,
                },
            );
        }
        Ok(())
    }

    pub(in crate::internal_port::aggregate_identity) fn witness_adjacency(
        &mut self,
        view: &InvariantStateView<'_>,
        entity: EntityId,
        outgoing: bool,
        kind: KindId,
    ) -> BuildResult<()> {
        let Some(witness) = &self.witness else {
            return Ok(());
        };
        if !witness.options.include_touched_revision_witness {
            return Ok(());
        }
        let (direction, storage_direction) = if outgoing {
            (Direction::Outgoing, AdjacencyDirection::Outgoing)
        } else {
            (Direction::Incoming, AdjacencyDirection::Incoming)
        };
        let key = (entity, direction, kind);
        self.checkpoint(1 + u64::from((witness.adjacencies.len() + 1).ilog2()))?;
        if !self
            .witness
            .as_ref()
            .unwrap()
            .adjacencies
            .contains_key(&key)
        {
            let revision =
                view.pinned_adjacency_revision(entity, kind, storage_direction, |n| {
                    self.checkpoint(n)
                })?;
            self.retain(extent::tree_entry::<AdjacencyKey, Option<VersionId>>())?;
            self.witness
                .as_mut()
                .unwrap()
                .adjacencies
                .insert(key, revision);
        }
        Ok(())
    }
}

pub(super) fn retained_bytes(witness: &PinnedAggregateTouchedWitness) -> u64 {
    (witness.ordered_walk_edges.capacity() * size_of::<RelationEdgeStep>()
        + witness.touched_entities.capacity() * size_of::<(EntityId, EntityRevision)>()
        + witness.touched_adjacencies.capacity()
            * size_of::<(EntityId, Direction, AdjacencyRevision)>()) as u64
}

pub(super) fn physical_walk(
    runtime_identity: u64,
    entity_kind: KindId,
    relation_kind: KindId,
    edges: &[RelationEdgeStep],
    work: &mut AggregateWork<'_, '_, '_, '_>,
) -> BuildResult<super::result::PinnedStructuralWalk> {
    use worth_relational_branch::internal_port::visibility::materialization::read_records::{
        projection::{RelationalEntityMetadata, RelationalRelationMetadata},
        reader::query_execution::pinned_walk::outcome::{
            PinnedStructuralWalkOwnerPort as _, PinnedStructuralWalkVisit,
        },
    };
    use worth_relational_contracts::internal_port::storage::data::read_records::RecordLifecycleState;

    let [RelationEdgeStep::Stored(first), ..] = edges else {
        return work.invalid(PlanDenial::InvalidPermutation);
    };
    let root = first.source;
    let mut visits = Vec::new();
    work.retain(
        (edges.len() as u64)
            .checked_mul(size_of::<PinnedStructuralWalkVisit>() as u64)
            .ok_or(MapKernelFailure::ResultCapacityExceeded)?,
    )?;
    visits
        .try_reserve_exact(edges.len())
        .map_err(|_| MapKernelFailure::Domain(PlanDenial::Execution(Cause::AllocationFailed)))?;
    let mut relations = BTreeMap::new();
    for (distance, step) in edges.iter().enumerate() {
        let RelationEdgeStep::Stored(edge) = step else {
            return work.invalid(PlanDenial::InvalidPermutation);
        };
        work.checkpoint(1 + u64::from((distance + 1).ilog2()))?;
        visits.push(PinnedStructuralWalkVisit {
            entity: RelationalEntityMetadata {
                entity_id: edge.source,
                kind_id: entity_kind,
                lifecycle: RecordLifecycleState::Live,
            },
            distance,
            root,
        });
        work.retain(extent::tree_entry::<
            crate::contracts::identity::data::record_ids::RelationId,
            RelationalRelationMetadata,
        >())?;
        relations.insert(
            edge.relation_id,
            RelationalRelationMetadata {
                relation_id: edge.relation_id,
                kind_id: edge.kind_id,
                lifecycle: RecordLifecycleState::Live,
                source: edge.source,
                target: edge.target,
            },
        );
    }
    Ok(super::result::PinnedStructuralWalk::from_aggregate_orbit(
        runtime_identity,
        entity_kind,
        relation_kind,
        visits,
        collect(relations.into_values(), work)?,
    ))
}
