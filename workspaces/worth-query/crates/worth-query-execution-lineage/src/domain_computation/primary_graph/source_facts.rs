//! Native physical read facts shared by Query and operation selection issuers.
//! These facts describe reads; they do not grant access or mint aggregate identity.
use super::derived_source::DerivedSourceDependencies;
use super::structural_walk::StructuralWalkDependencies;
use std::sync::Arc;
use worth_relational::facade::identity::EntityId;
pub mod allocation {
    pub use worth_query_execution_contracts::facade::SourceFactsAllocation;
}
pub mod authorization_currentness;
pub use authorization_currentness::map_source_authorization_currentness;
pub use authorization_currentness::validate_source_principal_facts;
pub mod builder;
pub mod descriptor;
pub mod indexed_relation;
pub mod retention;
pub mod revisions;
pub use allocation::SourceFactsAllocation;
pub use builder::SourceFactsBuilder;
pub use descriptor::encode_text;
pub use revisions::adjacency_direction_rank;
pub use revisions::{WorthQueryObservedAdjacencyRevision, WorthQueryObservedFieldRevision};

#[derive(Debug)]
pub struct SourceFacts {
    pub entities: Vec<EntityId>,
    pub aspects: Vec<WorthQueryObservedFieldRevision>,
    pub adjacencies: Vec<WorthQueryObservedAdjacencyRevision>,
    pub walks: Option<Arc<StructuralWalkDependencies>>,
    pub derived: Option<Arc<DerivedSourceDependencies>>,
    pub allocation: Option<Arc<SourceFactsAllocation>>,
}

impl SourceFacts {
    /// One direct scope root has a single canonical entity fact. There is no
    /// frontier to deduplicate or order before retaining that fact.
    pub fn for_entity(
        execution: &worth_execution::ExecutionRequest<'_, '_>,
        allocation: Option<&Arc<SourceFactsAllocation>>,
        entity: EntityId,
    ) -> Result<Self, worth_relational::facade::transactions::RelationalExecutionDenialCause> {
        if let Some(allocation) = allocation {
            allocation.claim_slice::<EntityId>(execution, 1)?;
        }
        let entities = builder::collect_facts(std::iter::once(entity))?;
        Ok(Self {
            entities,
            aspects: Vec::new(),
            adjacencies: Vec::new(),
            walks: None,
            derived: None,
            allocation: allocation.cloned(),
        })
    }
}

impl PartialEq for SourceFacts {
    fn eq(&self, other: &Self) -> bool {
        self.entities == other.entities
            && self.aspects == other.aspects
            && self.adjacencies == other.adjacencies
            && self.walks == other.walks
            && self.derived == other.derived
    }
}

impl Eq for SourceFacts {}

mod court_doors_for_test;
