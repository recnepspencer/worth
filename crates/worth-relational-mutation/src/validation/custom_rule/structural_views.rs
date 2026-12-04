use crate::contracts::derived_relation::definition::DerivedRelationHandleFieldsPort as _;
use crate::contracts::validation::data::custom_rule::errors::CustomInvariantTraversalError;
use crate::contracts::validation::data::descriptor::CustomInvariantAccessContractOwnerPort as _;
use worth_foundational::facade::AuthoritativeRecordAspectState;

use crate::contracts::identity::data::primitives::KindId;
use crate::contracts::identity::data::record_ids::{EntityId, RelationId};
use crate::validation::engine::state_view::InvariantStateView;
pub mod content;
pub mod derived_admission;
pub(crate) use derived_admission::DerivedAdmissionCache;

pub use crate::contracts::validation::data::structural_read::{
    StructuralReadError, StructuralRelationRecord,
};

#[derive(Clone)]
pub struct StructuralAspectStateView<'runtime> {
    state_view: InvariantStateView<'runtime>,
    work: super::CustomInvariantWorkMeter,
    access: std::sync::Arc<
        crate::contracts::validation::data::descriptor::CustomInvariantAccessContract,
    >,
}

impl<'runtime> StructuralAspectStateView<'runtime> {
    pub(crate) fn new(
        state_view: InvariantStateView<'runtime>,
        work: super::CustomInvariantWorkMeter,
        access: std::sync::Arc<
            crate::contracts::validation::data::descriptor::CustomInvariantAccessContract,
        >,
    ) -> Self {
        Self {
            state_view,
            work,
            access,
        }
    }

    pub fn entity_aspect_state(
        &self,
        entity_id: EntityId,
    ) -> Result<&'runtime AuthoritativeRecordAspectState, StructuralReadError> {
        if !self.work.try_charge_work(1) {
            return Err(StructuralReadError::WorkBudgetExceeded);
        }
        let metadata = self
            .state_view
            .entity_metadata(entity_id)
            .ok_or(StructuralReadError::RecordUnavailable)?;
        if !self.access.reads_entity(metadata.kind_id) {
            return Err(StructuralReadError::OutsideDeclaredAccess);
        }
        self.state_view
            .entity_aspect_state(entity_id)
            .ok_or(StructuralReadError::RecordUnavailable)
    }

    pub fn relation_aspect_state(
        &self,
        relation_id: RelationId,
    ) -> Result<&'runtime AuthoritativeRecordAspectState, StructuralReadError> {
        if !self.work.try_charge_work(1) {
            return Err(StructuralReadError::WorkBudgetExceeded);
        }
        let metadata = self
            .state_view
            .relation_metadata(relation_id)
            .ok_or(StructuralReadError::RecordUnavailable)?;
        if !self.access.reads_relation(metadata.kind_id) {
            return Err(StructuralReadError::OutsideDeclaredAccess);
        }
        self.state_view
            .relation_aspect_state(relation_id)
            .ok_or(StructuralReadError::RecordUnavailable)
    }
}

#[derive(Clone)]
pub struct StructuralRelationView<'runtime> {
    // Clones retain this exact immutable access/source. Rebinding resets it.
    pub(crate) derived_admissions: DerivedAdmissionCache,
    pub(crate) structural_source: Option<(
        worth_relational_branch::internal_port::schema::registry_custody::SchemaRegistryCustody,
        crate::validation::engine::InvariantSourceAffinity,
    )>,
    pub(crate) incoming_aggregate: Option<(
        &'runtime dyn super::incoming_aggregate::IncomingAggregateIndexes,
        super::incoming_aggregate::IncomingAggregateCandidate<'runtime>,
        bool,
    )>,
    state_view: InvariantStateView<'runtime>,
    execution: worth_execution::ExecutionRequest<'runtime, 'runtime>,
    work: super::CustomInvariantWorkMeter,
    pub(crate) access: std::sync::Arc<
        crate::contracts::validation::data::descriptor::CustomInvariantAccessContract,
    >,
    aggregate: Option<(
        crate::aggregate_identity::AggregateInvocation<'runtime>,
        bool,
    )>,
    #[cfg(test)]
    walk_observer: Option<std::sync::Arc<dyn Fn(StructuralWalkEventForTest) + Send + Sync>>,
}

#[cfg(test)]
pub(super) enum StructuralWalkEventForTest {
    Seed(EntityId),
    Entity(EntityId),
}

impl<'runtime> StructuralRelationView<'runtime> {
    pub fn aggregates(&self) -> crate::aggregate_identity::AggregateReadPort<'_, 'runtime> {
        crate::aggregate_identity::AggregateReadPort::new(self)
    }

    pub(crate) fn with_aggregate(
        mut self,
        source: Option<crate::aggregate_identity::AggregateInvocation<'runtime>>,
        committed: bool,
    ) -> Self {
        self.aggregate = source.map(|source| (source, committed));
        self
    }

    pub(crate) fn aggregate_read_parts(
        &self,
    ) -> (
        &InvariantStateView<'runtime>,
        worth_execution::ExecutionRequest<'runtime, 'runtime>,
        Option<(
            crate::aggregate_identity::AggregateInvocation<'runtime>,
            bool,
        )>,
    ) {
        (&self.state_view, self.execution, self.aggregate)
    }

    pub fn read_budget(&self) -> super::CustomInvariantReadBudget<'_> {
        super::CustomInvariantReadBudget::new(self.execution, &self.work)
    }

    pub(crate) fn work_meter(&self) -> super::CustomInvariantWorkMeter {
        self.work.clone()
    }

    pub(crate) fn new(
        state_view: InvariantStateView<'runtime>,
        execution: worth_execution::ExecutionRequest<'runtime, 'runtime>,
        work: super::CustomInvariantWorkMeter,
        access: std::sync::Arc<
            crate::contracts::validation::data::descriptor::CustomInvariantAccessContract,
        >,
    ) -> Self {
        Self {
            state_view,
            execution,
            work,
            access,
            structural_source: None,
            derived_admissions: Default::default(),
            aggregate: None,
            incoming_aggregate: None,
            #[cfg(test)]
            walk_observer: None,
        }
    }

    #[cfg(test)]
    pub(super) fn observe_walk_for_test(
        &mut self,
        observer: std::sync::Arc<dyn Fn(StructuralWalkEventForTest) + Send + Sync>,
    ) {
        self.walk_observer = Some(observer);
    }

    #[cfg(test)]
    pub(super) fn record_walk_visit_for_test(&self, entity: EntityId) {
        if let Some(observer) = &self.walk_observer {
            observer(StructuralWalkEventForTest::Entity(entity));
        }
    }

    #[cfg(test)]
    pub(super) fn record_walk_seed_for_test(&self, entity: EntityId) {
        if let Some(observer) = &self.walk_observer {
            observer(StructuralWalkEventForTest::Seed(entity));
        }
    }

    pub fn entity_kind(&self, entity_id: EntityId) -> Result<KindId, StructuralReadError> {
        self.entity_kind_observed(entity_id, || {})
    }

    pub(super) fn entity_kind_observed(
        &self,
        entity_id: EntityId,
        acquired: impl FnOnce(),
    ) -> Result<KindId, StructuralReadError> {
        if !self.work.try_charge_work(1) {
            return Err(StructuralReadError::WorkBudgetExceeded);
        }
        let metadata = self
            .state_view
            .entity_metadata(entity_id)
            .ok_or(StructuralReadError::RecordUnavailable)?;
        acquired();
        if !self.access.reads_entity(metadata.kind_id) {
            return Err(StructuralReadError::OutsideDeclaredAccess);
        }
        Ok(metadata.kind_id)
    }

    pub fn readable_entity_kind(
        &self,
        entity_id: EntityId,
    ) -> Result<Option<KindId>, StructuralReadError> {
        if !self.work.try_charge_work(1) {
            return Err(StructuralReadError::WorkBudgetExceeded);
        }
        let metadata = self
            .state_view
            .entity_metadata(entity_id)
            .ok_or(StructuralReadError::RecordUnavailable)?;
        Ok(self
            .access
            .reads_entity(metadata.kind_id)
            .then_some(metadata.kind_id))
    }

    pub fn require_entity_kind(&self, kind_id: KindId) -> Result<(), StructuralReadError> {
        if self.access.reads_entity(kind_id) {
            Ok(())
        } else {
            Err(StructuralReadError::OutsideDeclaredAccess)
        }
    }

    pub fn relation(
        &self,
        relation_id: RelationId,
    ) -> Result<StructuralRelationRecord, StructuralReadError> {
        if !self.work.try_charge_work(1) {
            return Err(StructuralReadError::WorkBudgetExceeded);
        }
        let metadata = self
            .state_view
            .relation_metadata(relation_id)
            .ok_or(StructuralReadError::RecordUnavailable)?;
        if !self.access.reads_relation(metadata.kind_id) {
            return Err(StructuralReadError::OutsideDeclaredAccess);
        }
        Ok(StructuralRelationRecord {
            relation_id: metadata.relation_id,
            kind_id: metadata.kind_id,
            source: metadata.source,
            target: metadata.target,
        })
    }

    pub fn require_relation_kind(&self, kind_id: KindId) -> Result<(), StructuralReadError> {
        if self.access.reads_relation(kind_id) {
            Ok(())
        } else {
            Err(StructuralReadError::OutsideDeclaredAccess)
        }
    }

    pub(crate) fn derived_source_relation(
        &self,
        id: RelationId,
        definition: &crate::derived_relation::DerivedRelationHandle,
    ) -> Result<Option<StructuralRelationRecord>, StructuralReadError> {
        let work = u64::try_from(definition.physical_sources().len())
            .ok()
            .and_then(|n| n.checked_add(1))
            .ok_or(StructuralReadError::WorkBudgetExceeded)?;
        if !self.work.try_charge_work(work) {
            return Err(StructuralReadError::WorkBudgetExceeded);
        }
        let Some(metadata) = self.state_view.relation_metadata(id) else {
            return Ok(None);
        };
        if !definition
            .physical_sources()
            .iter()
            .any(|(kind, _, _)| *kind == metadata.kind_id)
        {
            return Ok(None);
        }
        self.relation(id).map(Some)
    }

    pub(crate) fn require_derived_change_access(
        &self,
        definition: &crate::derived_relation::DerivedRelationHandle,
    ) -> Result<(), StructuralReadError> {
        for &kind in &definition.owner_entry().carriers {
            if !self.work.try_charge_work(1) {
                return Err(StructuralReadError::WorkBudgetExceeded);
            }
            if !self.access.affects_entity(kind) {
                return Err(StructuralReadError::OutsideDeclaredAccess);
            }
        }
        for &(kind, _, _) in definition.physical_sources() {
            if !self.work.try_charge_work(1) {
                return Err(StructuralReadError::WorkBudgetExceeded);
            }
            if !self.access.affects_relation(kind) {
                return Err(StructuralReadError::OutsideDeclaredAccess);
            }
        }
        Ok(())
    }

    pub fn outgoing_relations_for_entity(
        &self,
        entity_id: EntityId,
    ) -> Result<Vec<RelationId>, CustomInvariantTraversalError> {
        self.adjacency(entity_id, true)
    }
    pub fn incoming_relations_for_entity(
        &self,
        entity_id: EntityId,
    ) -> Result<Vec<RelationId>, CustomInvariantTraversalError> {
        self.adjacency(entity_id, false)
    }
    fn adjacency(
        &self,
        entity_id: EntityId,
        outgoing: bool,
    ) -> Result<Vec<RelationId>, CustomInvariantTraversalError> {
        if !self.work.try_charge(1) {
            return Err(work_exhausted());
        }
        let raw_count = self
            .state_view
            .relation_candidate_count(entity_id, outgoing);
        // Charge raw adjacency collection, owner visibility filtering, and declared
        // kind filtering before materializing or reading any candidate metadata.
        if !self.work.try_charge(raw_count.saturating_mul(3)) {
            return Err(work_exhausted());
        }
        let relations = if outgoing {
            self.state_view.outgoing_relations_for_entity(entity_id)
        } else {
            self.state_view.incoming_relations_for_entity(entity_id)
        };
        Ok(relations
            .into_iter()
            .filter(|id| {
                self.state_view
                    .relation_metadata(*id)
                    .is_some_and(|metadata| self.access.reads_relation(metadata.kind_id))
            })
            .collect())
    }
    pub fn all_relations_for_entity(
        &self,
        entity_id: EntityId,
    ) -> Result<Vec<RelationId>, CustomInvariantTraversalError> {
        let outgoing = self.outgoing_relations_for_entity(entity_id)?;
        let incoming = self.incoming_relations_for_entity(entity_id)?;
        if !self
            .work
            .try_charge(outgoing.len().saturating_add(incoming.len()))
        {
            return Err(work_exhausted());
        }
        Ok(outgoing
            .into_iter()
            .chain(incoming)
            .collect::<std::collections::BTreeSet<_>>()
            .into_iter()
            .collect())
    }
}

fn work_exhausted() -> CustomInvariantTraversalError {
    CustomInvariantTraversalError::new("custom invariant adjacency read exceeded its work budget")
}

#[path = "structural_views_owner_port.rs"]
mod owner_port;
pub use owner_port::{StructuralAspectStateViewOwnerPort, StructuralRelationViewOwnerPort};

pub use owner_port::StructuralRelationViewFixturePort;
