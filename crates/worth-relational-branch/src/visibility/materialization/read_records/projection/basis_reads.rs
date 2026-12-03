use crate::identity::data::{EntityId, KindId, PartitionId, RelationId};
use crate::storage::data::{EntityReadRecord, RelationReadRecord};

use super::exact_basis_reads::ExactProjectionReader;
use super::historical_basis_reads::HistoricalProjectionReader;
use super::VisibilityProjectionView;

impl VisibilityProjectionView {
    pub(crate) fn authoritative_entity_records(
        &self,
        execution: &worth_execution::ExecutionRequest<'_, '_>,
        kind_id: KindId,
    ) -> Result<Vec<EntityReadRecord>, crate::execution::denial_cause::RelationalExecutionDenialCause>
    {
        if !self.is_exact_basis() {
            self.demand_selected_scan(execution)?;
        }
        crate::visibility::materialization::read_records::read_work::metered_with_memory(
            execution,
            |context, memory| match &self.basis {
                crate::visibility::snapshot_states::SnapshotStateBasis::Exact(basis) => {
                    ExactProjectionReader::new(self, basis.projection_root()).entity_records(
                        execution,
                        kind_id,
                        &mut |units| context.checkpoint(units),
                        memory,
                    )
                }
                crate::visibility::snapshot_states::SnapshotStateBasis::Historical(basis) => {
                    HistoricalProjectionReader::new(self, basis).entity_records(
                        kind_id,
                        &mut |units| context.checkpoint(units),
                        memory,
                    )
                }
            },
            |result| {
                result
                    .as_ref()
                    .map_or(0, super::super::read_footprint::entities)
            },
        )?
    }

    pub(crate) fn authoritative_entity_record(
        &self,
        execution: &worth_execution::ExecutionRequest<'_, '_>,
        entity_id: EntityId,
    ) -> Result<
        Option<EntityReadRecord>,
        crate::execution::denial_cause::RelationalExecutionDenialCause,
    > {
        if let crate::visibility::snapshot_states::SnapshotStateBasis::Exact(basis) = &self.basis {
            let lease = self.demand_exact_record_lazy(
                execution,
                entity_id.partition_id,
                crate::storage::residency::RegionRecordLocus::entity(entity_id),
            )?;
            let registry = basis.projection_root().schema_authority().registry();
            return crate::visibility::materialization::read_records::read_work::point_with_quote(
                execution,
                || match lease.as_ref().and_then(|l| l.head_view()) {
                    Some(head) => super::super::read_work::record_quote::entity_head(
                        registry,
                        head,
                        entity_id.slot_index(),
                    ),
                    None => Ok(0),
                },
                || {
                    lease
                        .as_ref()
                        .and_then(|l| l.head_view())
                        .and_then(|head| head.entity_record(registry, entity_id))
                },
                |record| {
                    record
                        .as_ref()
                        .map_or(0, super::super::read_footprint::entity)
                },
            );
        }
        self.demand_selected_regions(execution, [entity_id.partition_id])?;
        crate::visibility::materialization::read_records::read_work::point_with_quote(
            execution,
            || super::ProjectionRecordSource::candidate_entity_heap_for_id(self, entity_id),
            || match &self.basis {
                crate::visibility::snapshot_states::SnapshotStateBasis::Exact(basis) => {
                    ExactProjectionReader::new(self, basis.projection_root())
                        .entity_record(entity_id)
                }
                crate::visibility::snapshot_states::SnapshotStateBasis::Historical(basis) => {
                    HistoricalProjectionReader::new(self, basis).entity_record(entity_id)
                }
            },
            |record| {
                record
                    .as_ref()
                    .map_or(0, super::super::read_footprint::entity)
            },
        )
    }

    pub(crate) fn all_authoritative_entity_records(
        &self,
        execution: &worth_execution::ExecutionRequest<'_, '_>,
    ) -> Result<Vec<EntityReadRecord>, crate::execution::denial_cause::RelationalExecutionDenialCause>
    {
        self.demand_selected_scan(execution)?;
        super::super::read_work::metered_with_memory(
            execution,
            |context, memory| match &self.basis {
                crate::visibility::snapshot_states::SnapshotStateBasis::Exact(basis) => {
                    ExactProjectionReader::new(self, basis.projection_root())
                        .all_entity_records(&mut |units| context.checkpoint(units), memory)
                }
                crate::visibility::snapshot_states::SnapshotStateBasis::Historical(basis) => {
                    HistoricalProjectionReader::new(self, basis)
                        .all_entity_records(&mut |units| context.checkpoint(units), memory)
                }
            },
            |answer| {
                answer
                    .as_ref()
                    .map_or(0, super::super::read_footprint::entities)
            },
        )?
    }

    pub(crate) fn authoritative_entity_records_in(
        &self,
        execution: &worth_execution::ExecutionRequest<'_, '_>,
        partition_id: PartitionId,
        kind_id: KindId,
    ) -> Result<Vec<EntityReadRecord>, crate::execution::denial_cause::RelationalExecutionDenialCause>
    {
        if !self.is_exact_basis() {
            self.demand_selected_regions(execution, [partition_id])?;
        }
        crate::visibility::materialization::read_records::read_work::metered_with_memory(
            execution,
            |context, memory| match &self.basis {
                crate::visibility::snapshot_states::SnapshotStateBasis::Exact(basis) => {
                    ExactProjectionReader::new(self, basis.projection_root()).entity_records_in(
                        execution,
                        partition_id,
                        kind_id,
                        &mut |units| context.checkpoint(units),
                        memory,
                    )
                }
                crate::visibility::snapshot_states::SnapshotStateBasis::Historical(basis) => {
                    HistoricalProjectionReader::new(self, basis).entity_records_in(
                        partition_id,
                        kind_id,
                        &mut |units| context.checkpoint(units),
                        memory,
                    )
                }
            },
            |result| {
                result
                    .as_ref()
                    .map_or(0, super::super::read_footprint::entities)
            },
        )?
    }

    pub(crate) fn authoritative_relation_records(
        &self,
        execution: &worth_execution::ExecutionRequest<'_, '_>,
        kind_id: KindId,
    ) -> Result<
        Vec<RelationReadRecord>,
        crate::execution::denial_cause::RelationalExecutionDenialCause,
    > {
        if !self.is_exact_basis() {
            self.demand_selected_scan(execution)?;
        }
        crate::visibility::materialization::read_records::read_work::metered_with_memory(
            execution,
            |context, memory| match &self.basis {
                crate::visibility::snapshot_states::SnapshotStateBasis::Exact(basis) => {
                    ExactProjectionReader::new(self, basis.projection_root()).relation_records(
                        execution,
                        kind_id,
                        &mut |units| context.checkpoint(units),
                        memory,
                    )
                }
                crate::visibility::snapshot_states::SnapshotStateBasis::Historical(basis) => {
                    HistoricalProjectionReader::new(self, basis).relation_records(
                        kind_id,
                        &mut |units| context.checkpoint(units),
                        memory,
                    )
                }
            },
            |result| {
                result
                    .as_ref()
                    .map_or(0, super::super::read_footprint::relations)
            },
        )?
    }

    pub(crate) fn authoritative_relation_record(
        &self,
        execution: &worth_execution::ExecutionRequest<'_, '_>,
        relation_id: RelationId,
    ) -> Result<
        Option<RelationReadRecord>,
        crate::execution::denial_cause::RelationalExecutionDenialCause,
    > {
        if let crate::visibility::snapshot_states::SnapshotStateBasis::Exact(basis) = &self.basis {
            let lease = self.demand_exact_record_lazy(
                execution,
                relation_id.partition_id,
                crate::storage::residency::RegionRecordLocus::relation(relation_id),
            )?;
            let registry = basis.projection_root().schema_authority().registry();
            return super::super::read_work::point_with_quote(
                execution,
                || match lease.as_ref().and_then(|l| l.head_view()) {
                    Some(head) => super::super::read_work::record_quote::relation_head(
                        registry,
                        head,
                        relation_id.slot_index(),
                    ),
                    None => Ok(0),
                },
                || {
                    lease
                        .as_ref()
                        .and_then(|l| l.head_view())
                        .and_then(|head| head.relation_record(registry, relation_id))
                },
                |record| {
                    record
                        .as_ref()
                        .map_or(0, super::super::read_footprint::relation)
                },
            );
        }
        self.demand_selected_regions(execution, [relation_id.partition_id])?;
        super::super::read_work::point_with_quote(
            execution,
            || super::ProjectionRecordSource::candidate_relation_heap_for_id(self, relation_id),
            || self.project_relation_record(relation_id),
            |record| {
                record
                    .as_ref()
                    .map_or(0, super::super::read_footprint::relation)
            },
        )
    }

    pub(crate) fn all_authoritative_relation_records(
        &self,
        execution: &worth_execution::ExecutionRequest<'_, '_>,
    ) -> Result<
        Vec<RelationReadRecord>,
        crate::execution::denial_cause::RelationalExecutionDenialCause,
    > {
        self.demand_selected_scan(execution)?;
        super::super::read_work::metered_with_memory(
            execution,
            |context, memory| match &self.basis {
                crate::visibility::snapshot_states::SnapshotStateBasis::Exact(basis) => {
                    ExactProjectionReader::new(self, basis.projection_root())
                        .all_relation_records(&mut |units| context.checkpoint(units), memory)
                }
                crate::visibility::snapshot_states::SnapshotStateBasis::Historical(basis) => {
                    HistoricalProjectionReader::new(self, basis)
                        .all_relation_records(&mut |units| context.checkpoint(units), memory)
                }
            },
            |answer| {
                answer
                    .as_ref()
                    .map_or(0, super::super::read_footprint::relations)
            },
        )?
    }

    pub(crate) fn authoritative_relation_records_in(
        &self,
        execution: &worth_execution::ExecutionRequest<'_, '_>,
        partition_id: PartitionId,
        kind_id: KindId,
    ) -> Result<
        Vec<RelationReadRecord>,
        crate::execution::denial_cause::RelationalExecutionDenialCause,
    > {
        if !self.is_exact_basis() {
            self.demand_selected_regions(execution, [partition_id])?;
        }
        crate::visibility::materialization::read_records::read_work::metered_with_memory(
            execution,
            |context, memory| match &self.basis {
                crate::visibility::snapshot_states::SnapshotStateBasis::Exact(basis) => {
                    ExactProjectionReader::new(self, basis.projection_root()).relation_records_in(
                        execution,
                        partition_id,
                        kind_id,
                        &mut |units| context.checkpoint(units),
                        memory,
                    )
                }
                crate::visibility::snapshot_states::SnapshotStateBasis::Historical(basis) => {
                    HistoricalProjectionReader::new(self, basis).relation_records_in(
                        partition_id,
                        kind_id,
                        &mut |units| context.checkpoint(units),
                        memory,
                    )
                }
            },
            |result| {
                result
                    .as_ref()
                    .map_or(0, super::super::read_footprint::relations)
            },
        )?
    }
    pub(super) fn project_relation_record(
        &self,
        relation_id: RelationId,
    ) -> Option<RelationReadRecord> {
        match &self.basis {
            crate::visibility::snapshot_states::SnapshotStateBasis::Exact(basis) => self
                .admitted_head_region(relation_id.partition_id)?
                .relation_record(
                    basis.projection_root().schema_authority().registry(),
                    relation_id,
                ),
            crate::visibility::snapshot_states::SnapshotStateBasis::Historical(basis) => {
                HistoricalProjectionReader::new(self, basis).relation_record(relation_id)
            }
        }
    }
}

mod port;
pub use port::VisibilityProjectionViewFixturePort;
