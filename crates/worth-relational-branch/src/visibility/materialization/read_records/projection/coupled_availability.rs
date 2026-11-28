//! A successor read reports the first unavailable entity its chain touched.
use super::VisibilityProjectionView;
use crate::identity::data::EntityId;
use std::sync::OnceLock;

#[derive(Debug)]
pub struct CoupledReadAvailability {
    entities: Vec<EntityId>,
    unavailable: OnceLock<EntityId>,
}
impl CoupledReadAvailability {
    pub fn new(entities: Vec<EntityId>) -> Self {
        Self {
            entities,
            unavailable: OnceLock::new(),
        }
    }

    pub fn entities(&self) -> &[EntityId] {
        &self.entities
    }

    pub fn unavailable(&self) -> Option<EntityId> {
        self.unavailable.get().copied()
    }

    pub fn mark_unavailable(&self, entity: EntityId) {
        if self.entities.binary_search(&entity).is_ok() {
            let _ = self.unavailable.set(entity);
        }
    }
}
impl VisibilityProjectionView {
    /// A link to a chain-created record can survive retraction when a
    /// different member wrote it. The record is unavailable in this image.
    /// Keep the original request's admission for the reached endpoint.
    pub fn coupled_relation_endpoint_coherent(
        &self,
        execution: &worth_execution::ExecutionRequest<'_, '_>,
        entity: EntityId,
    ) -> Result<bool, crate::execution::RelationalExecutionDenialCause> {
        let Some(chain) = &self.coupled_availability else {
            return Ok(true);
        };
        execution.consult()?;
        if chain.entities().binary_search(&entity).is_err() {
            return Ok(true);
        }
        self.entity_record_with_projection_scope(
            execution,
            entity,
            super::ProjectionAspectScope::empty(),
            |_| Some(()),
        )
        .map(|present| present.is_some())
    }

    pub(super) fn mark_coupled_entity_unavailable(&self, entity: EntityId) {
        if let Some(availability) = &self.coupled_availability {
            availability.mark_unavailable(entity);
        }
    }
}
