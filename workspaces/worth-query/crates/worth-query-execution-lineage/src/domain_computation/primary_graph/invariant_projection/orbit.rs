//! Exact-snapshot aggregate identity paired with complete business successor truth.
use super::{WorthQueryApplicationInvariantProjectionReader, WorthQueryInvariantEntityIdentity};
use crate::domain_computation::primary_graph::aggregate_identity::WorthQueryAggregateIdentity;
use crate::domain_computation::primary_graph::structural_walk::StructuralWalkObservation;
use worth_query_execution_contracts::facade::WorthQueryInvariantProjectionTraversalDenial as Denial;
use worth_query_execution_contracts::facade::WorthQueryInvariantProjectionTraversalDenialKind as Kind;
use worth_query_installation::facade::{ApplicationRelationRef, ApplicationSchema};
pub mod result;
pub use result::WorthQueryInvariantProjectionOrbit;

impl<Schema: ApplicationSchema> WorthQueryApplicationInvariantProjectionReader<'_, Schema> {
    /// Inspect the complete orbit in successor order from its current anchor.
    /// This read admits every business member through the projection scope;
    /// it does not record a publication decision dependency.
    pub fn orbit<Relation, Entity>(
        &mut self,
        relation: ApplicationRelationRef<Schema, Relation, Entity, Entity>,
        member: &WorthQueryInvariantEntityIdentity<Schema, Entity>,
    ) -> Result<WorthQueryInvariantProjectionOrbit<Schema, Relation, Entity>, Denial> {
        let execution = *self.execution;
        let result = execution.run_native_with_checkpoint(|context| {
            let layout = self
                .layout
                .relation(relation.name())
                .cloned()
                .ok_or_else(|| Denial::new(Kind::RelationNotInstalled, relation.name()))?;
            if !self.identity_is_local(member, relation.from()) || member.kind != layout.from {
                return Err(Denial::new(Kind::ForeignIdentity, relation.name()));
            }
            if !layout.orbit {
                return Err(Denial::new(Kind::NotOrbitRelation, relation.name()));
            }
            if layout.from != layout.to {
                return Err(Denial::new(Kind::InvalidOrbit, relation.name()));
            }
            let aggregate = self.read_aggregate_identity(
                layout.from,
                crate::domain_computation::primary_graph::aggregate_observation::AggregateSelection::OrbitRelation(layout.kind),
                member.entity_id,
                relation.name(),
                None,
            )?;
            let observation = StructuralWalkObservation::from_orbit(
                std::sync::Arc::clone(&aggregate), &execution, context, None,
            ).map_err(|cause| self.walk_stop(cause, relation.name()))?;
            self.admit_aggregate_entities(&aggregate, context, relation.name())?;
            let walk = super::WorthQueryInvariantProjectionWalk::new(
                observation, Some(member), self.authority_identity,
                self.native.candidate_identity().map(|id| id.qualification()),
            );
            Ok(WorthQueryInvariantProjectionOrbit::new(
                aggregate,
                walk,
                self.binding_identity.clone(),
                layout.kind,
            ))
        });
        match result {
            Ok((answer, _)) => answer,
            Err(stop) => Err(self.walk_stop(stop.into(), relation.name())),
        }
    }

    /// Select a persistent name through the same complete orbit inspection.
    /// A name grants no read, write or history-disclosure authority.
    pub fn orbit_of<Relation, Entity>(
        &mut self,
        relation: ApplicationRelationRef<Schema, Relation, Entity, Entity>,
        member: &WorthQueryInvariantEntityIdentity<Schema, Entity>,
    ) -> Result<WorthQueryAggregateIdentity<Schema, Relation>, Denial> {
        Ok(self.orbit(relation, member)?.identity().clone())
    }
}
