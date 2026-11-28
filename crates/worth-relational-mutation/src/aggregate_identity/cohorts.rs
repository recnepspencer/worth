//! Complete affected graph cohorts using Native frontier mechanics.
use crate::contracts::schema::data::relation_integrity::aggregate::source::{
    AggregateIdentitySource, AggregateIdentitySourceOwnerPort as _,
};
use std::collections::{BTreeMap, BTreeSet};

use super::changes::AggregateChanges;
use crate::authority::mutation::AdjacencyDeltaKind;
use crate::contracts::graph_member::key::NativeMemberKey as Member;
use crate::contracts::identity::data::record_ids::{EntityId, RelationId};
use crate::contracts::schema::data::relation_integrity::aggregate::AggregateIdentityContractDeclaration;
use crate::contracts::schema::data::RelationalSchemaRegistry;
pub mod checked_components;
pub mod components;
pub mod derived;
mod orbit;
pub(super) mod scoped;
pub mod stored;
use crate::contracts::structural_traversal::{walk as walk_native_breadth_first, BreadthFirstRead};
use crate::contracts::transactions::data::primitives::RecordRef;
use crate::validation::engine::state_view::InvariantStateView;
pub(super) use stored::read_stored_group;
use worth_foundational::facade::AggregateIdentity;

use super::observations::Acquisition;
use super::preparation::{AggregateWork, BuildResult, PlanDenial};
use super::record::AggregateRecord;
use super::retention_extent as extent;
use super::PriorAggregate;

#[derive(Clone)]
pub(super) struct StoredAggregate {
    pub(super) entity: EntityId,
    pub(super) record: AggregateRecord,
}
pub(super) struct CollectedCohorts {
    pub(super) prior: Vec<PriorAggregate>,
    pub(super) proposed: Vec<BTreeSet<Member>>,
    pub(super) rows: BTreeMap<AggregateIdentity, StoredAggregate>,
    pub(super) memberships: BTreeMap<Member, (RelationId, AggregateIdentity)>,
}

pub(super) enum Cohorts {
    Named(TouchedAggregatePartitionFact),
    Unnamed(CollectedCohorts),
}

/// A graph partition change, ready for publication to resolve its member names.
#[derive(Debug)]
pub struct TouchedAggregatePartitionFact {
    scheme: super::AggregateGroupScheme,
    prior: Vec<BTreeSet<Member>>,
    proposed: Vec<BTreeSet<Member>>,
}

impl TouchedAggregatePartitionFact {
    pub fn scheme(&self) -> &super::AggregateGroupScheme {
        &self.scheme
    }

    pub fn prior(&self) -> &[BTreeSet<Member>] {
        &self.prior
    }

    pub fn proposed(&self) -> &[BTreeSet<Member>] {
        &self.proposed
    }

    pub(super) fn retained_bytes(&self) -> u64 {
        let groups = self.prior.iter().chain(&self.proposed);
        self.scheme.id().as_str().len() as u64
            + (self.prior.capacity() + self.proposed.capacity()) as u64
                * extent::vector_entry::<BTreeSet<Member>>()
            + groups
                .map(|group| group.len() as u64 * extent::tree_entry::<Member, ()>())
                .sum::<u64>()
    }
}

pub(super) fn collect(
    execution: &worth_execution::ExecutionRequest<'_, '_>,
    contract: &AggregateIdentityContractDeclaration,
    registry: &RelationalSchemaRegistry,
    before: &InvariantStateView<'_>,
    after: &InvariantStateView<'_>,
    effect: &AggregateChanges,
    work: &mut AggregateWork<'_, '_, '_, '_>,
) -> BuildResult<Option<Cohorts>> {
    if contract.source.derived_relation().is_some() {
        return derived::collect(execution, contract, registry, before, after, effect, work);
    }
    let mut seeds = BTreeSet::new();
    let mut additions: BTreeMap<EntityId, BTreeSet<RelationId>> = BTreeMap::new();
    for delta in &effect.adjacency {
        work.checkpoint(1)?;
        if !contract.source.contains_stored_relation(delta.kind_id) {
            continue;
        }
        let (source, target) = match delta.kind {
            AdjacencyDeltaKind::Created { source, target }
            | AdjacencyDeltaKind::Deleted { source, target } => (source, target),
        };
        work.retain(extent::affected_delta())?;
        seeds.extend([source, target]);
        if matches!(delta.kind, AdjacencyDeltaKind::Created { .. }) {
            additions
                .entry(source)
                .or_default()
                .insert(delta.relation_id);
        }
    }
    for record in &effect.records {
        work.checkpoint(1)?;
        let RecordRef::Entity(entity) = record else {
            continue;
        };
        let old = before.entity_metadata(*entity);
        if old.is_some() {
            work.acquired(Acquisition::Entity)?;
        }
        let new = after.entity_metadata(*entity);
        if new.is_some() {
            work.acquired(Acquisition::Entity)?;
        }
        if old
            .as_ref()
            .is_some_and(|entry| entry.kind_id == contract.member_kind)
            != new
                .as_ref()
                .is_some_and(|entry| entry.kind_id == contract.member_kind)
        {
            work.retain(extent::seed())?;
            seeds.insert(*entity);
        }
    }
    if seeds.is_empty() {
        return Ok(None);
    }
    let prior_groups = groups(&seeds, before, contract, &BTreeMap::new(), work)?;
    // A severed component can contain no directly named endpoint after deletion.
    for group in &prior_groups {
        for &member in group {
            work.retain(extent::seed())?;
            seeds.insert(member);
        }
    }
    let proposed = match contract.source {
        AggregateIdentitySource::Orbit(_) => groups(&seeds, after, contract, &additions, work)?,
        AggregateIdentitySource::Components { .. } => components::maintain(
            execution,
            &seeds,
            &prior_groups,
            before,
            after,
            contract,
            effect,
            work,
        )?,
        AggregateIdentitySource::DerivedOrbit { .. }
        | AggregateIdentitySource::DerivedComponents { .. } => {
            return work.invalid(PlanDenial::DefinitionUnavailable)
        }
    };
    let proposed = proposed
        .into_iter()
        .map(|group| tagged_group(group, work))
        .collect::<BuildResult<Vec<_>>>()?;
    let prior = prior_groups
        .into_iter()
        .map(|group| tagged_group(group, work))
        .collect::<BuildResult<Vec<_>>>()?;
    finish(contract, registry, before, prior, proposed, work).map(Some)
}

fn finish(
    contract: &AggregateIdentityContractDeclaration,
    registry: &RelationalSchemaRegistry,
    before: &InvariantStateView<'_>,
    prior: Vec<BTreeSet<Member>>,
    proposed: Vec<BTreeSet<Member>>,
    work: &mut AggregateWork<'_, '_, '_, '_>,
) -> BuildResult<Cohorts> {
    if let Some(scheme) = contract.group_scheme(registry) {
        return Ok(Cohorts::Named(TouchedAggregatePartitionFact {
            scheme,
            prior,
            proposed,
        }));
    }
    let mut collected = CollectedCohorts {
        prior: Vec::new(),
        proposed,
        rows: BTreeMap::new(),
        memberships: BTreeMap::new(),
    };
    for members in prior {
        let stored = read_stored_group(
            before,
            &members,
            contract,
            registry,
            &mut collected.memberships,
            work,
        )?;
        if collected.rows.contains_key(&stored.record.identity) {
            return work.invalid(PlanDenial::InvalidStoredIdentity);
        }
        collected.prior.push(PriorAggregate {
            identity: stored.record.identity,
            members,
        });
        collected.rows.insert(stored.record.identity, stored);
    }
    Ok(Cohorts::Unnamed(collected))
}

/// Physical discovery keeps its fixed-width source path. Only the common
/// coordinator receives tagged keys; no projected case is coerced to EntityId.
fn tagged_group(
    group: BTreeSet<EntityId>,
    work: &mut AggregateWork<'_, '_, '_, '_>,
) -> BuildResult<BTreeSet<Member>> {
    work.retain(
        (group.len() as u64)
            .checked_mul(extent::tree_entry::<Member, ()>())
            .ok_or(worth_execution::MapKernelFailure::ResultCapacityExceeded)?,
    )?;
    Ok(group.into_iter().map(Member::Entity).collect())
}

pub(super) fn single_seed(
    member: &Member,
    work: &mut AggregateWork<'_, '_, '_, '_>,
) -> BuildResult<BTreeSet<Member>> {
    work.retain(extent::tree_entry::<Member, ()>())?;
    Ok(BTreeSet::from([member.clone()]))
}

pub(super) fn member_groups(
    seeds: &BTreeSet<Member>,
    view: &InvariantStateView<'_>,
    contract: &AggregateIdentityContractDeclaration,
    registry: &RelationalSchemaRegistry,
    endpoints: Option<&scoped::EndpointAvailability<'_, '_>>,
    work: &mut AggregateWork<'_, '_, '_, '_>,
) -> BuildResult<Vec<BTreeSet<Member>>> {
    if contract.source.derived_relation().is_some() {
        return derived::groups(registry, contract, seeds, view, endpoints, work);
    }
    let mut physical = BTreeSet::new();
    for member in seeds {
        let Some(entity) = member.entity() else {
            return work.invalid(PlanDenial::WrongMemberKind);
        };
        work.retain(extent::seed())?;
        physical.insert(entity);
    }
    groups_with_endpoints(&physical, view, contract, &BTreeMap::new(), endpoints, work)?
        .into_iter()
        .map(|group| tagged_group(group, work))
        .collect()
}

pub(super) fn groups(
    seeds: &BTreeSet<EntityId>,
    view: &InvariantStateView<'_>,
    contract: &AggregateIdentityContractDeclaration,
    additions: &BTreeMap<EntityId, BTreeSet<RelationId>>,
    work: &mut AggregateWork<'_, '_, '_, '_>,
) -> BuildResult<Vec<BTreeSet<EntityId>>> {
    groups_with_endpoints(seeds, view, contract, additions, None, work)
}

fn groups_with_endpoints(
    seeds: &BTreeSet<EntityId>,
    view: &InvariantStateView<'_>,
    contract: &AggregateIdentityContractDeclaration,
    additions: &BTreeMap<EntityId, BTreeSet<RelationId>>,
    endpoints: Option<&scoped::EndpointAvailability<'_, '_>>,
    work: &mut AggregateWork<'_, '_, '_, '_>,
) -> BuildResult<Vec<BTreeSet<EntityId>>> {
    if contract.source.stored_relations().is_none() {
        return work.invalid(PlanDenial::DefinitionUnavailable);
    }
    if matches!(contract.source, AggregateIdentitySource::Components { .. }) {
        return components::groups(seeds, view, contract, endpoints, work);
    }
    let mut visited = BTreeSet::new();
    let mut groups = Vec::new();
    for &seed in seeds {
        work.checkpoint(1)?;
        if visited.contains(&seed) {
            continue;
        }
        if view.entity_metadata(seed).is_none() {
            continue;
        }
        work.acquired(Acquisition::Entity)?;
        let members = walk_native_breadth_first(
            &[seed],
            &mut orbit::OrbitRead {
                view,
                contract,
                additions,
                endpoints,
                work,
            },
        )?;
        for &member in &members {
            work.retain(extent::seed())?;
            visited.insert(member);
        }
        work.retain(extent::group())?;
        groups.push(members);
    }
    Ok(groups)
}

fn source_candidates(
    view: &InvariantStateView<'_>,
    entity: EntityId,
    kind: crate::contracts::identity::data::primitives::KindId,
    outgoing: bool,
    work: &mut AggregateWork<'_, '_, '_, '_>,
) -> BuildResult<BTreeSet<RelationId>> {
    use worth_relational_storage::internal_port::storage::partition::AdjacencyDirection;
    let direction = if outgoing {
        AdjacencyDirection::Outgoing
    } else {
        AdjacencyDirection::Incoming
    };
    let ids = view.try_kind_relation_candidates(entity, kind, direction, |units, bytes| {
        work.checkpoint(units)?;
        if bytes != 0 {
            work.retain(bytes)?;
        }
        Ok::<_, worth_execution::MapKernelFailure<PlanDenial>>(())
    })?;
    work.acquired_source(Acquisition::Adjacency)?;
    work.witness_adjacency(view, entity, outgoing, kind)?;
    Ok(ids)
}

pub(super) fn outgoing(
    view: &InvariantStateView<'_>,
    entity: EntityId,
    work: &mut AggregateWork<'_, '_, '_, '_>,
) -> BuildResult<Vec<RelationId>> {
    adjacency(view, entity, true, work)
}

pub(super) fn adjacency(
    view: &InvariantStateView<'_>,
    entity: EntityId,
    outgoing: bool,
    work: &mut AggregateWork<'_, '_, '_, '_>,
) -> BuildResult<Vec<RelationId>> {
    let count = view.relation_candidate_count(entity, outgoing) as u64;
    work.retain(
        count
            .saturating_mul(extent::relation_candidate())
            .saturating_add(extent::empty_candidate()),
    )?;
    work.checkpoint(count.saturating_mul(8).saturating_add(1))?;
    let ids = if outgoing {
        view.outgoing_relations_for_entity_observed(entity, || {
            work.acquired(Acquisition::Relation)
        })?
    } else {
        view.incoming_relations_for_entity_observed(entity, || {
            work.acquired(Acquisition::Relation)
        })?
    };
    work.acquired(Acquisition::Adjacency)?;
    Ok(ids)
}
