//! Exact field and adjacency observations survive a rejected row.
use super::{funding::{lookup_work, Funding}, Cause, QueryPlanDenial};
use std::collections::{BTreeMap, BTreeSet};
use worth_execution::ExecutionMemoryReservation;
use worth_foundational::facade::AspectFieldLocator;
use worth_relational_branch::internal_port::visibility::materialization::read_records::projection::view::VisibilityProjectionView;
use worth_relational_contracts::internal_port::{
    aggregate_identity::pinned_witness::RelationalAdjacencyDirection,
    identity::data::{EntityId, KindId, VersionId},
};
use worth_relational_storage::internal_port::storage::data::RelationalFieldRevision;

#[derive(Debug)]
pub struct QueryPlanWitness {
    entities: BTreeMap<EntityId, KindId>,
    fields: BTreeMap<(EntityId, AspectFieldLocator), (KindId, Option<RelationalFieldRevision>)>,
    adjacencies: BTreeSet<QueryAdjacencyWitness>,
    memory: Option<ExecutionMemoryReservation>,
    pub(super) relation_fields: Vec<super::QueryRelationFieldWitness>,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub struct QueryAdjacencyWitness {
    pub anchor: EntityId,
    pub kind: KindId,
    pub direction: RelationalAdjacencyDirection,
    pub revision: Option<VersionId>,
}

impl QueryPlanWitness {
    pub(super) fn new(funding: &Funding<'_, '_, '_, '_, '_, '_>) -> Result<Self, QueryPlanDenial> {
        Ok(Self {
            entities: BTreeMap::new(),
            fields: BTreeMap::new(),
            adjacencies: BTreeSet::new(),
            memory: funding.reserve(0)?,
            relation_fields: Vec::new(),
        })
    }

    pub fn entities(&self) -> impl Iterator<Item = EntityId> + '_ {
        self.entities.keys().copied()
    }

    pub fn fields(
        &self,
    ) -> impl Iterator<
        Item = (
            EntityId,
            KindId,
            &AspectFieldLocator,
            Option<RelationalFieldRevision>,
        ),
    > + '_ {
        self.fields
            .iter()
            .map(|((entity, locator), &(kind, revision))| (*entity, kind, locator, revision))
    }

    pub fn adjacencies(&self) -> impl Iterator<Item = QueryAdjacencyWitness> + '_ {
        self.adjacencies.iter().copied()
    }

    pub fn relation_fields(&self) -> &[super::QueryRelationFieldWitness] {
        &self.relation_fields
    }

    pub fn take_relation_fields(&mut self) -> Vec<super::QueryRelationFieldWitness> {
        std::mem::take(&mut self.relation_fields)
    }

    pub(super) fn entity(
        &mut self,
        entity: EntityId,
        kind: KindId,
        funding: &mut Funding<'_, '_, '_, '_, '_, '_>,
    ) -> Result<(), QueryPlanDenial> {
        funding.work(lookup_work(self.entities.len()))?;
        if let std::collections::btree_map::Entry::Vacant(entry) = self.entities.entry(entity) {
            funding.grow(&mut self.memory, tree_entry::<(EntityId, KindId)>())?;
            entry.insert(kind);
        }
        Ok(())
    }

    pub(super) fn field(
        &mut self,
        projection: &VisibilityProjectionView,
        entity: EntityId,
        kind: KindId,
        locator: &AspectFieldLocator,
        funding: &mut Funding<'_, '_, '_, '_, '_, '_>,
    ) -> Result<(), QueryPlanDenial> {
        let text = locator.aspect().aspect_key().as_str().len() as u64
            + locator
                .field_path()
                .fields()
                .first()
                .map_or(0, |f| f.as_str().len() as u64);
        funding.work(
            lookup_work(self.fields.len())
                .checked_mul(text + 1)
                .ok_or(Cause::WorkCounterOverflow)?,
        )?;
        // The key owns its locator so the witness survives consumption of the plan.
        let _key = funding.reserve(text + size_of::<AspectFieldLocator>() as u64)?;
        let key = (entity, locator.clone());
        if let std::collections::btree_map::Entry::Vacant(entry) = self.fields.entry(key) {
            let native = projection.entity_field_revision_admitted(
                funding.request,
                entity,
                locator,
                |work| funding.work(work),
            )??;
            funding.grow(
                &mut self.memory,
                tree_entry::<(
                    (EntityId, AspectFieldLocator),
                    (KindId, Option<RelationalFieldRevision>),
                )>() + text as usize
                    + size_of::<worth_foundational::facade::FieldKey>(),
            )?;
            entry.insert((kind, native));
        }
        Ok(())
    }

    pub(super) fn adjacency(
        &mut self,
        fact: QueryAdjacencyWitness,
        funding: &mut Funding<'_, '_, '_, '_, '_, '_>,
    ) -> Result<(), QueryPlanDenial> {
        funding.work(lookup_work(self.adjacencies.len()))?;
        if !self.adjacencies.contains(&fact) {
            funding.grow(&mut self.memory, tree_entry::<QueryAdjacencyWitness>())?;
            self.adjacencies.insert(fact);
        }
        Ok(())
    }
}

pub(super) fn tree_entry<T>() -> usize {
    // A new node can allocate storage for eleven entries and twelve links.
    11 * size_of::<T>() + 16 * size_of::<usize>()
}
