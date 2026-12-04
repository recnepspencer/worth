use super::{read_execution_denial, RootSelectionWork, WorthQueryApplicationReadExecutionDenial};
use crate::domain_computation::primary_graph::application_query::{
    observed_source::{
        DeclaredManagedIndexSelection, DeclaredOrbitSelection, WorthQueryObservedFieldRevision,
        WorthQueryObservedRootSelection,
    },
    read_execution::{relational_read_denial, WorthQueryApplicationReadExecutionDenialKind},
};
use std::sync::Arc;
use worth_foundational::facade::{AspectKey, FieldKey};
use worth_relational::facade::{identity::EntityId, runtime::VisibilityProjectionView};
use {
    crate::domain_computation::primary_graph::{
        source_facts::{SourceFacts, SourceFactsAllocation, SourceFactsBuilder},
        structural_walk::StructuralWalkDependencies,
        WorthQueryPrimaryGraphLayout,
    },
    worth_query_execution_contracts::facade::SourceFactReadDenial,
};

#[derive(Default)]
pub struct RootPathSourceBuilder {
    facts: SourceFactsBuilder,
    orbit: Option<DeclaredOrbitSelection>,
    managed_index: Option<DeclaredManagedIndexSelection>,
}
impl RootPathSourceBuilder {
    pub fn for_material_source(
        execution: &worth_execution::ExecutionRequest<'_, '_>,
        allocation: Option<&Arc<SourceFactsAllocation>>,
    ) -> Result<Self, WorthQueryApplicationReadExecutionDenial> {
        let mut source = Self::default();
        if let Some(allocation) = allocation {
            source
                .facts
                .protect(execution, allocation)
                .map_err(|cause| source_denial(cause, "material source seed"))?;
        }
        Ok(source)
    }
    pub fn observe_entity(
        &mut self,
        execution: &worth_execution::ExecutionRequest<'_, '_>,
        entity: EntityId,
    ) -> Result<bool, WorthQueryApplicationReadExecutionDenial> {
        self.facts
            .observe_entity(execution, entity)
            .map_err(|cause| relational_read_denial(cause, "source entity allocation"))
    }
    pub fn set_walks(&mut self, walks: Arc<StructuralWalkDependencies>) {
        self.facts.set_walks(walks);
    }
    pub fn set_orbit(&mut self, orbit: DeclaredOrbitSelection) {
        self.orbit = Some(orbit);
    }
    pub fn set_managed_index(&mut self, selection: DeclaredManagedIndexSelection) {
        self.managed_index = Some(selection);
    }
    pub fn observe_guard_field(
        &mut self,
        execution: &worth_execution::ExecutionRequest<'_, '_>,
        projection: &VisibilityProjectionView,
        graph: &WorthQueryPrimaryGraphLayout,
        entity: EntityId,
        entity_name: &str,
        aspect: &AspectKey,
        field: &FieldKey,
        work: &mut RootSelectionWork,
    ) -> Result<WorthQueryObservedFieldRevision, WorthQueryApplicationReadExecutionDenial> {
        if !self
            .facts
            .has_field(execution, entity, aspect, field)
            .map_err(|cause| relational_read_denial(cause, entity_name))?
        {
            work.charge_source_observation(entity_name)?;
        }
        self.facts
            .observe_guard_field(
                execution,
                projection,
                graph,
                entity,
                entity_name,
                aspect,
                field,
            )
            .map_err(|denial| source_denial(denial, entity_name))
    }
    pub fn record_native_witness(
        &mut self,
        execution: &worth_execution::ExecutionRequest<'_, '_>,
        graph: &WorthQueryPrimaryGraphLayout,
        witness: &worth_relational::facade::runtime::QueryPlanWitness,
        work: &mut RootSelectionWork<'_>,
        subject: &str,
    ) -> Result<(), WorthQueryApplicationReadExecutionDenial> {
        use crate::domain_computation::primary_graph::application_query::observed_source::WorthQueryObservedAdjacencyRevision;
        let stop = |cause| relational_read_denial(cause, subject);
        let unavailable = || {
            read_execution_denial(
                WorthQueryApplicationReadExecutionDenialKind::ProjectionUnavailable,
                subject,
            )
        };
        for entity in witness.entities() {
            work.charge_source_observation(subject)?;
            self.observe_entity(execution, entity)?;
        }
        for (entity, kind, locator, native_revision) in witness.fields() {
            work.charge_source_observation(subject)?;
            let entity_name = graph.entity_name(kind).ok_or_else(unavailable)?;
            let aspect = locator.aspect().aspect_key();
            let [field] = locator.field_path().fields() else {
                return Err(unavailable());
            };
            let contract_revision = graph
                .aspect_contract(entity_name, aspect)
                .ok_or_else(unavailable)?
                .revision();
            self.facts
                .record_field(
                    execution,
                    WorthQueryObservedFieldRevision {
                        entity,
                        entity_name: entity_name.to_owned(),
                        aspect: aspect.clone(),
                        field: field.clone(),
                        contract_revision,
                        native_revision,
                    },
                )
                .map_err(stop)?;
        }
        for adjacency in witness.adjacencies() {
            work.charge_source_observation(subject)?;
            self.facts
                .record_adjacency(
                    execution,
                    WorthQueryObservedAdjacencyRevision {
                        anchor: adjacency.anchor,
                        relation_kind: adjacency.kind,
                        direction: adjacency.direction,
                        native_revision: adjacency.revision,
                        comparison_work_limit: 1,
                        endpoints: Vec::new(),
                    },
                )
                .map_err(stop)?;
        }
        Ok(())
    }
    pub fn finish(
        self,
        execution: &worth_execution::ExecutionRequest<'_, '_>,
    ) -> Result<Arc<WorthQueryObservedRootSelection>, WorthQueryApplicationReadExecutionDenial>
    {
        let facts = self
            .facts
            .finish(execution)
            .map_err(|cause| relational_read_denial(cause, "source witness allocation"))?;
        facts
            .admit_container::<WorthQueryObservedRootSelection>(execution)
            .map_err(|cause| relational_read_denial(cause, "source witness allocation"))?;
        let source = match self.managed_index {
            Some(managed) => {
                let allocation = facts.allocation.as_ref().ok_or_else(|| {
                    read_execution_denial(
                        WorthQueryApplicationReadExecutionDenialKind::ProjectionUnavailable,
                        "managed selection custody",
                    )
                })?;
                super::super::super::one_shot::outcome::material::MaterialCompletion::new(
                    execution, allocation,
                )
                .work(DeclaredManagedIndexSelection::descriptor_work())
                .map_err(|cause| relational_read_denial(cause, "managed selection descriptor"))?;
                WorthQueryObservedRootSelection::with_managed_index(facts, managed)
            }
            None => WorthQueryObservedRootSelection::new(facts, self.orbit),
        };
        Ok(Arc::new(source))
    }
}
fn source_denial(
    denial: SourceFactReadDenial,
    subject: &str,
) -> WorthQueryApplicationReadExecutionDenial {
    match denial {
        SourceFactReadDenial::Execution(cause) => relational_read_denial(cause, subject),
        SourceFactReadDenial::Unavailable => read_execution_denial(
            WorthQueryApplicationReadExecutionDenialKind::ProjectionUnavailable,
            subject,
        ),
        SourceFactReadDenial::WorkLimitExceeded => read_execution_denial(
            WorthQueryApplicationReadExecutionDenialKind::WorkLimitExceeded,
            subject,
        ),
    }
}

pub(super) fn direct_root_source(
    execution: &worth_execution::ExecutionRequest<'_, '_>,
    entity: EntityId,
    allocation: Option<&Arc<SourceFactsAllocation>>,
) -> Result<Arc<WorthQueryObservedRootSelection>, WorthQueryApplicationReadExecutionDenial> {
    let denied = |cause| relational_read_denial(cause, "source witness allocation");
    let facts = SourceFacts::for_entity(execution, allocation, entity).map_err(denied)?;
    facts
        .admit_container::<WorthQueryObservedRootSelection>(execution)
        .map_err(denied)?;
    Ok(Arc::new(WorthQueryObservedRootSelection::new(facts, None)))
}
