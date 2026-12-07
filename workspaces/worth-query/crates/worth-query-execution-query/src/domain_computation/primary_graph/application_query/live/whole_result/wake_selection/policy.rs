//! Exact authorization addresses from a completed admission.
use worth_execution::ExecutionRequest;
use worth_query_execution_lineage::facade::primary_graph::output_lineage::invalidation::fact_key::FactPostingKey;
use worth_relational::facade::{
    authorization::{
        RelationalAuthorizationObservationEvidence, RelationalAuthorizationReachabilityDependency,
        RelationalAuthorizationTraversalDirection,
    },
    identity::EntityId,
    indexes::ReachabilityDirection,
};

use super::{FootprintStop, PublicationTouchKeys, WorthQueryApplicationQueryGovernance};
use crate::domain_computation::{
    authorization::{
        WorthQueryInstalledAuthorizationRegistry, WorthQueryRetainedAuthorizationDecisionFacts,
    },
    primary_graph::application_attempt::WorthQueryApplicationAdjacencyDirection,
};

mod capability;

pub(in super::super) struct WakePolicyEvidence<'a> {
    pub registry: &'a WorthQueryInstalledAuthorizationRegistry,
    pub read: &'a WorthQueryRetainedAuthorizationDecisionFacts,
    pub governance: &'a WorthQueryApplicationQueryGovernance,
    pub principal: EntityId,
    pub scope: EntityId,
}

impl WakePolicyEvidence<'_> {
    pub(super) fn capture(
        &self,
        execution: &ExecutionRequest<'_, '_>,
    ) -> Result<Option<PublicationTouchKeys>, FootprintStop> {
        use WorthQueryRetainedAuthorizationDecisionFacts::{Abilities, Capability, Principal};
        let mut keys = PublicationTouchKeys::new(execution)?;
        // A global principal stays current while its registry revision does,
        // which selection checks separately, and while its branch grant
        // subject still holds the same identity: that subject is branch truth.
        if let Some(global) = self.read.global_principal() {
            keys.include_key(execution, FactPostingKey::EntityLifecycle(global.subject()))?;
            keys.include_field(execution, global.subject(), global.subject_locator())?;
        }
        match self.read {
            Principal(_) => {}
            Abilities { decisions, .. } => {
                for decision in decisions {
                    let Some(observation) = decision.source_observation() else {
                        return Ok(None);
                    };
                    include_read_observation(execution, &mut keys, observation)?;
                }
            }
            Capability(_) => return Ok(None),
        }
        if let Some(authorization) = self.governance.authorization()
            && !capability::include(execution, &mut keys, self, authorization)?
        {
            return Ok(None);
        }
        Ok(Some(keys))
    }
}

fn include_read_observation(
    execution: &ExecutionRequest<'_, '_>,
    keys: &mut PublicationTouchKeys,
    observation: &RelationalAuthorizationObservationEvidence,
) -> Result<(), FootprintStop> {
    for path in observation.paths() {
        for &entity in path.entities() {
            keys.include_key(execution, FactPostingKey::EntityLifecycle(entity))?;
        }
        for &relation in path.relations() {
            keys.include_key(execution, FactPostingKey::RelationLifecycle(relation))?;
        }
        for read in path.adjacency_lists() {
            keys.include_key(
                execution,
                FactPostingKey::Adjacency {
                    kind: read.relation_kind(),
                    anchor: read.entity(),
                    direction: adjacency_direction(read.direction()),
                },
            )?;
        }
        for (entity, field) in path.fields() {
            keys.include_field(execution, *entity, field)?;
        }
        for read in path.reachability_reads() {
            use RelationalAuthorizationReachabilityDependency::{Pair, Range};
            let (index, root, direction) = match *read {
                Pair { index, from, .. } => (index, from, ReachabilityDirection::Descendants),
                Range {
                    index,
                    root,
                    direction,
                } => (index, root, direction),
            };
            keys.include_key(execution, FactPostingKey::IndexDefinition(index))?;
            keys.include_key(
                execution,
                FactPostingKey::ReachabilityRow(index, root, direction),
            )?;
        }
    }
    Ok(())
}

fn adjacency_direction(
    direction: RelationalAuthorizationTraversalDirection,
) -> WorthQueryApplicationAdjacencyDirection {
    match direction {
        RelationalAuthorizationTraversalDirection::Forward => {
            WorthQueryApplicationAdjacencyDirection::Outgoing
        }
        RelationalAuthorizationTraversalDirection::Reverse => {
            WorthQueryApplicationAdjacencyDirection::Incoming
        }
    }
}
