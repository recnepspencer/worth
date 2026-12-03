//! Point metadata for one exact retired entity at an admitted immutable root.
use super::VisibilityProjectionView;
use crate::identity::data::{EntityId, KindId, VersionId};
use crate::storage::data::RecordLifecycleState;

/// Read evidence of deletion, without an entity payload or live entity authority.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct RelationalEntityRetirement {
    entity: EntityId,
    kind: KindId,
    created_at: VersionId,
    deleted_at: VersionId,
}

impl RelationalEntityRetirement {
    pub const fn entity_id(self) -> EntityId {
        self.entity
    }
    pub const fn kind_id(self) -> KindId {
        self.kind
    }
    pub const fn created_at_version(self) -> VersionId {
        self.created_at
    }
    pub const fn deleted_at_version(self) -> VersionId {
        self.deleted_at
    }
}

impl VisibilityProjectionView {
    /// One exact identity lookup. Missing, live, reused, wildcard, or historical
    /// identities have no retirement evidence. No aspect state is materialized.
    pub fn read_entity_retirement(
        &self,
        execution: &worth_execution::ExecutionRequest<'_, '_>,
        entity: EntityId,
    ) -> Result<
        Option<RelationalEntityRetirement>,
        crate::execution::denial_cause::RelationalExecutionDenialCause,
    > {
        crate::execution::request_custody::check_request(execution)?;
        if !self.is_exact_basis() || entity.generation.is_zero() {
            return Ok(None);
        }
        let Some(lease) = self.demand_exact_record_lazy(
            execution,
            entity.partition_id,
            crate::storage::residency::RegionRecordLocus::entity(entity),
        )?
        else {
            return Ok(None);
        };
        let Some(partition) = lease.head_view() else {
            return Ok(None);
        };
        Ok(RelationalEntityRetirement::from_head(
            partition,
            entity,
            self.version_id(),
        ))
    }
}
impl RelationalEntityRetirement {
    pub(crate) fn from_head(
        partition: crate::storage::residency::RelationalRegionHeadView<'_>,
        entity: EntityId,
        version: VersionId,
    ) -> Option<Self> {
        let slot = partition.entity_arena().get_slot(entity.slot_index())?;
        if slot.generation() != entity.generation_value()
            || slot.lifecycle() != RecordLifecycleState::DeletedRetained
        {
            return None;
        }
        let deleted_at = slot.retired_at()?;
        if deleted_at > version {
            return None;
        }
        Some(RelationalEntityRetirement {
            entity,
            kind: slot.kind_id()?,
            created_at: partition
                .entity_arena()
                .created_at_for_slot(entity.slot_index())?,
            deleted_at,
        })
    }
}
