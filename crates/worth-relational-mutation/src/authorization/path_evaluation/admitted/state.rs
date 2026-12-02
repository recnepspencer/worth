use crate::authorization::admission::{self, ObservationResult};
use crate::authorization::dependency_collection::RelationalAuthorizationDependencySets;
use crate::authorization::evidence::RelationalAuthorizationPathDependencies;
use crate::authorization::{
    RelationalAuthorizationAdjacencyDependency, RelationalAuthorizationBudgetedObservationStop,
    RelationalAuthorizationObservationAdmission, RelationalAuthorizationObservationCounters,
};
use crate::contracts::identity::data::record_ids::{EntityId, RelationId};
use crate::contracts::schema::data::aspect_contracts::lowered_plan::AspectContractPlanCatalog;
use worth_relational_branch::internal_port::visibility::materialization::read_records::projection::view::VisibilityProjectionView;
use worth_foundational::facade::AspectFieldLocator;

#[derive(Debug, Eq, Ord, PartialEq, PartialOrd)]
pub(in crate::internal_port::authorization) struct Witness {
    pub(in crate::internal_port::authorization) entities: Vec<EntityId>,
}
impl Witness {
    pub(in crate::internal_port::authorization) fn current(&self) -> EntityId {
        *self
            .entities
            .last()
            .expect(/* Proof: Witness and plan construction seed the principal before appending path entries; no operation removes that initial entry. */ "a witness retains its principal")
    }
    pub(in crate::internal_port::authorization) fn entity_at(&self, ordinal: usize) -> Option<EntityId> {
        self.entities.get(ordinal).copied()
    }
}
pub(in crate::internal_port::authorization) struct Context<'r, 'v> {
    pub(in crate::internal_port::authorization) aspect_plans: &'r AspectContractPlanCatalog,
    pub(in crate::internal_port::authorization) view: &'v VisibilityProjectionView,
}
pub(in crate::internal_port::authorization) struct State<'a, A> {
    pub(in crate::internal_port::authorization) dependencies: RelationalAuthorizationDependencySets,
    pub(in crate::internal_port::authorization) counters: &'a mut RelationalAuthorizationObservationCounters,
    pub(in crate::internal_port::authorization) admission: &'a mut A,
}
impl<'a, A: RelationalAuthorizationObservationAdmission> State<'a, A> {
    pub(in crate::internal_port::authorization) fn new(
        principal: EntityId,
        counters: &'a mut RelationalAuthorizationObservationCounters,
        admission: &'a mut A,
    ) -> ObservationResult<Self, A> {
        admission::ordered_insert::<A, EntityId>(admission, 0, 1, 0)?;
        Ok(Self {
            dependencies: RelationalAuthorizationDependencySets::new(principal),
            counters,
            admission,
        })
    }
    pub(in crate::internal_port::authorization) fn entity(&mut self, entity: EntityId) -> ObservationResult<(), A> {
        admission::ordered_insert::<A, EntityId>(
            self.admission,
            self.dependencies.entities.len(),
            1,
            0,
        )?;
        self.dependencies.entities.insert(entity);
        Ok(())
    }
    pub(in crate::internal_port::authorization) fn relation(
        &mut self,
        relation: RelationId,
    ) -> ObservationResult<(), A> {
        admission::ordered_insert::<A, RelationId>(
            self.admission,
            self.dependencies.relations.len(),
            1,
            0,
        )?;
        self.dependencies.relations.insert(relation);
        Ok(())
    }
    pub(in crate::internal_port::authorization) fn adjacency(
        &mut self,
        adjacency: RelationalAuthorizationAdjacencyDependency,
    ) -> ObservationResult<(), A> {
        admission::ordered_insert::<A, RelationalAuthorizationAdjacencyDependency>(
            self.admission,
            self.dependencies.adjacencies.len(),
            1,
            0,
        )?;
        self.dependencies.adjacencies.insert(adjacency);
        Ok(())
    }
    pub(in crate::internal_port::authorization) fn field(
        &mut self,
        entity: EntityId,
        field: &AspectFieldLocator,
    ) -> ObservationResult<(), A> {
        admission::prepare(
            self.admission,
            field.field_path().fields().len() as u64 + 1,
            0,
        )?;
        let width = field
            .field_path()
            .fields()
            .iter()
            .try_fold(
                field.aspect().aspect_key().as_str().len(),
                |width, field| width.checked_add(field.as_str().len()),
            )
            .and_then(|width| width.checked_add(1))
            .ok_or(RelationalAuthorizationBudgetedObservationStop::AccountingOverflow)?;
        admission::ordered_insert::<A, (EntityId, AspectFieldLocator)>(
            self.admission,
            self.dependencies.fields.len(),
            width,
            field.owned_allocation_capacity_bytes(),
        )?;
        admission::prepare(self.admission, width as u64, 0)?;
        self.dependencies.fields.insert((entity, field.clone()));
        Ok(())
    }
    pub(in crate::internal_port::authorization) fn finish(
        self,
    ) -> ObservationResult<RelationalAuthorizationPathDependencies, A> {
        admission::array::<A, EntityId>(self.admission, self.dependencies.entities.len())?;
        admission::array::<A, RelationId>(self.admission, self.dependencies.relations.len())?;
        admission::array::<A, RelationalAuthorizationAdjacencyDependency>(
            self.admission,
            self.dependencies.adjacencies.len(),
        )?;
        admission::array::<A, (EntityId, AspectFieldLocator)>(
            self.admission,
            self.dependencies.fields.len(),
        )?;
        Ok(self.dependencies.finish())
    }
}
