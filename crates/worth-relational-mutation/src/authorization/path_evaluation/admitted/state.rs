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
use std::collections::BTreeSet;
use worth_foundational::facade::AspectFieldLocator;

#[derive(Clone, Debug, Eq, Ord, PartialEq, PartialOrd)]
pub(in crate::internal_port::authorization) struct Witness {
    pub(super) entities: Vec<EntityId>,
}
impl Witness {
    pub(in crate::internal_port::authorization) fn current(&self) -> EntityId {
        *self
            .entities
            .last()
            .expect(/* Proof: Witness and plan construction seed the principal before appending path entries; no operation removes that initial entry. */ "a witness retains its principal")
    }
    pub(super) fn entity_at(&self, ordinal: usize) -> Option<EntityId> {
        self.entities.get(ordinal).copied()
    }
    /// Insert this witness extended by `next` into `target`, admitting the copy.
    pub(super) fn extend_into<A: RelationalAuthorizationObservationAdmission>(
        &self,
        next: EntityId,
        target: &mut BTreeSet<Witness>,
        state: &mut State<'_, A>,
    ) -> ObservationResult<(), A> {
        let count = self
            .entities
            .len()
            .checked_add(1)
            .ok_or(RelationalAuthorizationBudgetedObservationStop::AccountingOverflow)?;
        admission::ordered_insert::<A, Witness>(state.admission, target.len(), count, 0)?;
        admission::array::<A, EntityId>(state.admission, count)?;
        let mut entities = Vec::with_capacity(count);
        entities.extend_from_slice(&self.entities);
        entities.push(next);
        target.insert(Witness { entities });
        Ok(())
    }
}
pub(in crate::internal_port::authorization) struct Context<'r, 'v> {
    pub(in crate::internal_port::authorization) aspect_plans: &'r AspectContractPlanCatalog,
    pub(in crate::internal_port::authorization) view: &'v VisibilityProjectionView,
    pub(in crate::internal_port::authorization) closures:
        &'r crate::authorization::RelationalAuthorizationReachabilityIndexes,
}
pub(in crate::internal_port::authorization) struct State<'a, A> {
    pub(super) dependencies: RelationalAuthorizationDependencySets,
    pub(in crate::internal_port::authorization) counters:
        &'a mut RelationalAuthorizationObservationCounters,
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
    pub(super) fn entity(&mut self, entity: EntityId) -> ObservationResult<(), A> {
        admission::ordered_insert::<A, EntityId>(
            self.admission,
            self.dependencies.entities.len(),
            1,
            0,
        )?;
        self.dependencies.entities.insert(entity);
        Ok(())
    }
    pub(super) fn relation(&mut self, relation: RelationId) -> ObservationResult<(), A> {
        admission::ordered_insert::<A, RelationId>(
            self.admission,
            self.dependencies.relations.len(),
            1,
            0,
        )?;
        self.dependencies.relations.insert(relation);
        Ok(())
    }
    pub(super) fn adjacency(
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
    pub(super) fn reachability(
        &mut self,
        read: crate::authorization::RelationalAuthorizationReachabilityDependency,
    ) -> ObservationResult<(), A> {
        admission::ordered_insert::<A, crate::authorization::RelationalAuthorizationReachabilityDependency>(
            self.admission,
            self.dependencies.reachability.len(),
            1,
            0,
        )?;
        self.dependencies.reachability.insert(read);
        Ok(())
    }
    pub(super) fn field(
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
            field.owned_retained_bytes(),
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
        admission::array::<A, crate::authorization::RelationalAuthorizationReachabilityDependency>(
            self.admission,
            self.dependencies.reachability.len(),
        )?;
        Ok(self.dependencies.finish())
    }
}
