//! The additional quota for a bounded walk that outgrows its direct footprint.
use std::{collections::BTreeSet, sync::Arc};

use crate::contracts::identity::data::primitives::VersionId;
use crate::contracts::identity::data::record_ids::{EntityId, RelationId};
use crate::contracts::validation::data::custom_rule::touched_scope::TouchedStructuralSet;
use crate::contracts::validation::data::descriptor::{
    CustomInvariantAccessContract, CustomInvariantAccessContractOwnerPort as _,
};
use crate::validation::engine::{state_view::InvariantStateView, InvariantObservation};

use super::super::{scope_planner::relation_endpoints::retains_entity, CustomInvariantWorkMeter};
use super::CustomInvariantTraversalError;

pub(in crate::internal_port::validation::custom_rule) struct TraversalNeighborhood<'state> {
    observation: &'state InvariantObservation<'state>,
    version: VersionId,
    current_version: VersionId,
    captured: Arc<TouchedStructuralSet>,
}

impl<'state> TraversalNeighborhood<'state> {
    pub(in crate::internal_port::validation::custom_rule) fn new(
        observation: &'state InvariantObservation<'state>,
        version: VersionId,
        current_version: VersionId,
        captured: Arc<TouchedStructuralSet>,
    ) -> Self {
        Self {
            observation,
            version,
            current_version,
            captured,
        }
    }

    pub(super) fn additional_extent(
        &self,
        touched: &TouchedStructuralSet,
        access: &CustomInvariantAccessContract,
        work: &CustomInvariantWorkMeter,
    ) -> Result<usize, CustomInvariantTraversalError> {
        let enforcement = InvariantStateView::new(
            self.observation.enforcement_partition_access(),
            self.observation.enforcement_version_id(self.version),
        );
        let proposed = InvariantStateView::new(
            self.observation.custom_enforcement_partition_access(),
            self.observation.custom_enforcement_version_id(self.version),
        );
        let committed = InvariantStateView::new(
            self.observation.custom_committed_partition_access(),
            self.current_version,
        );
        let (mut neighbors, mut incident) = self.incident_records(&enforcement, access, work)?;
        neighbors.retain(|id| {
            touched
                .direct_visible_entity_ids()
                .binary_search(id)
                .is_err()
                && retains_entity(*id, &self.captured, &proposed, &committed, access, work)
        });
        incident.retain(|id| {
            touched.visible_relation_ids().binary_search(id).is_err()
                && work.try_charge_work(2)
                && proposed
                    .relation_metadata(*id)
                    .or_else(|| committed.relation_metadata(*id))
                    .is_some_and(|metadata| access.affects_relation(metadata.kind_id))
        });
        if !work.try_charge_work(0) {
            return Err(work_exhausted());
        }
        Ok(neighbors.len().saturating_add(incident.len()))
    }

    fn incident_records(
        &self,
        enforcement: &InvariantStateView<'_>,
        access: &CustomInvariantAccessContract,
        work: &CustomInvariantWorkMeter,
    ) -> Result<(BTreeSet<EntityId>, BTreeSet<RelationId>), CustomInvariantTraversalError> {
        let mut neighbors = BTreeSet::new();
        let mut incident = BTreeSet::new();
        for &entity in self.captured.direct_visible_entity_ids() {
            if !work.try_charge(1) {
                return Err(work_exhausted());
            }
            if enforcement
                .entity_metadata(entity)
                .is_some_and(|metadata| !access.affects_entity(metadata.kind_id))
            {
                continue;
            }
            for outgoing in [true, false] {
                let raw = enforcement.relation_candidate_count(entity, outgoing);
                if !work.try_charge(raw.saturating_mul(3)) {
                    return Err(work_exhausted());
                }
                for &id in enforcement.relation_candidates(entity, outgoing).iter() {
                    let Some(metadata) = enforcement.relation_metadata(id) else {
                        continue;
                    };
                    if metadata.source != entity && metadata.target != entity {
                        continue;
                    }
                    neighbors.extend([metadata.source, metadata.target]);
                    incident.insert(id);
                }
            }
        }
        Ok((neighbors, incident))
    }
}

fn work_exhausted() -> CustomInvariantTraversalError {
    CustomInvariantTraversalError::new("custom invariant traversal exceeded its work budget")
}
