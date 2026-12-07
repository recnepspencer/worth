//! Projection operation demands preserve the selected root and runtime dictionary.
use super::VisibilityProjectionView;
use crate::execution::denial_cause::RelationalExecutionDenialCause;
use crate::identity::data::{PartitionId, RelationId};
use crate::storage::residency::{
    PartitionHeadProbe, RegionRecordLocus, RelationalRegionHeadView, SparseMissSink, SparseNeed,
};
impl VisibilityProjectionView {
    pub(in crate::internal_port::visibility::materialization::read_records) fn admitted_head_region(
        &self,
        id: PartitionId,
    ) -> Option<crate::storage::residency::RelationalRegionHeadView<'_>> {
        if let Some(resident) = &self.resident {
            return resident.head_region(id);
        }
        self.basis.root()?.accepted_head_region_view(id)
    }
    /// The exact row whose adjacency discovery already acquired custody.
    pub(super) fn admitted_adjacency_slot(
        &self,
        partition: PartitionId,
        locus: RegionRecordLocus,
    ) -> Result<Option<RelationalRegionHeadView<'_>>, RelationalExecutionDenialCause> {
        if let Some(full) = self.admitted_head_region(partition) {
            return Ok(Some(full));
        }
        let Some(root) = self.basis.root() else {
            return Ok(None);
        };
        match root.probe_head_region(partition) {
            PartitionHeadProbe::Absent => Ok(None),
            PartitionHeadProbe::Resident(head) => Ok(Some(head)),
            PartitionHeadProbe::Sparse(lease) if lease.holds_slot(locus.domain, locus.slot) => {
                Ok(Some(lease.view(&AdmittedAdjacencyRead, false)))
            }
            _ => Err(crate::storage::residency::RelationalResidencyDemandFailure::from(
                crate::storage::data::RelationalStorageUnavailable {
                    subject: crate::storage::data::RelationalStorageSubject::Region(partition),
                    cause: crate::storage::data::RelationalStorageUnavailableCause::SourceUnavailable,
                },
            ).into()),
        }
    }

    pub(super) fn admitted_adjacency_relation(
        &self,
        id: RelationId,
    ) -> Result<Option<RelationalRegionHeadView<'_>>, RelationalExecutionDenialCause> {
        if self.is_exact_basis() {
            self.admitted_adjacency_slot(id.partition_id, RegionRecordLocus::relation(id))
        } else {
            Ok(None)
        }
    }

    pub(super) fn quote_adjacency_relation(
        &self,
        id: RelationId,
        head: Option<RelationalRegionHeadView<'_>>,
    ) -> Result<u64, RelationalExecutionDenialCause> {
        if self.is_exact_basis() {
            return match (head, self.selected_schema()) {
                (Some(head), Some(schema)) => super::super::read_work::record_quote::relation_head(
                    schema.registry,
                    head,
                    id.slot_index(),
                ),
                _ => Ok(0),
            };
        }
        super::ProjectionRecordSource::candidate_relation_heap_for_id(self, id)
    }

    pub(super) fn project_adjacency_relation(
        &self,
        id: RelationId,
        head: Option<RelationalRegionHeadView<'_>>,
    ) -> Option<crate::storage::data::RelationReadRecord> {
        if self.is_exact_basis() {
            return head?.relation_record(self.selected_schema()?.registry, id);
        }
        self.project_relation_record(id)
    }

    pub(crate) fn demand_regions_head(
        &self,
        execution: &worth_execution::ExecutionRequest<'_, '_>,
        partitions: impl IntoIterator<Item = PartitionId>,
    ) -> Result<(), RelationalExecutionDenialCause> {
        crate::execution::request_custody::check_request(execution)?;
        if let Some(resident) = &self.resident {
            resident.demand_regions_head(execution, partitions)?;
        } else if let Some(root) = self.basis.root() {
            root.demand_regions_head(execution, &self.symbols, partitions)?;
        }
        Ok(())
    }

    /// Lazy single-record demand for exact-basis point reads: if the region is
    /// already Head/Full resident, returns its Head lease with zero I/O; if
    /// cold and backed by `REG11` head pages, faults only the single page
    /// containing `locus` and admits its symbols.
    pub(crate) fn demand_exact_record_lazy(
        &self,
        execution: &worth_execution::ExecutionRequest<'_, '_>,
        partition: PartitionId,
        locus: crate::storage::residency::RegionRecordLocus,
    ) -> Result<Option<crate::storage::residency::RegionRecordLease>, RelationalExecutionDenialCause>
    {
        crate::execution::request_custody::check_request(execution)?;
        execution.record_read_work(worth_execution::ReadWorkKind::RecordProbe);
        if let Some(resident) = &self.resident {
            let root = resident.basis().projection_root();
            let Some(lease) = root.borrow_region_record_lazy(execution, partition, locus)? else {
                return Ok(None);
            };
            lease.admit_symbols(execution, &self.symbols)?;
            return Ok(Some(lease));
        }
        let Some(root) = self.basis.root() else {
            return Ok(None);
        };
        let Some(lease) = root.borrow_region_record_lazy(execution, partition, locus)? else {
            return Ok(None);
        };
        lease.admit_symbols(execution, &self.symbols)?;
        Ok(Some(lease))
    }

    pub(super) fn demand_selected_scan(
        &self,
        execution: &worth_execution::ExecutionRequest<'_, '_>,
    ) -> Result<(), RelationalExecutionDenialCause> {
        if self.is_exact_basis() {
            if let Some(root) = self.basis.root() {
                self.demand_regions_head(execution, root.partition_ids_iter())?;
            } else {
                crate::execution::request_custody::check_request(execution)?;
            }
            Ok(())
        } else {
            self.demand_all_full(execution)
        }
    }
    pub(super) fn demand_selected_regions(
        &self,
        execution: &worth_execution::ExecutionRequest<'_, '_>,
        partitions: impl IntoIterator<Item = PartitionId>,
    ) -> Result<(), RelationalExecutionDenialCause> {
        if self.is_exact_basis() {
            self.demand_regions_head(execution, partitions)
        } else {
            self.demand_regions_full(execution, partitions)
        }
    }

    pub(crate) fn demand_all_full(
        &self,
        execution: &worth_execution::ExecutionRequest<'_, '_>,
    ) -> Result<(), RelationalExecutionDenialCause> {
        crate::execution::request_custody::check_request(execution)?;
        if let Some(resident) = &self.resident {
            resident
                .demand_regions_full(execution, resident.projection_root().partition_ids_iter())?;
        } else if let Some(root) = self.basis.root() {
            root.demand_all_full(execution, &self.symbols)?;
        }
        Ok(())
    }
    pub(crate) fn demand_regions_full(
        &self,
        execution: &worth_execution::ExecutionRequest<'_, '_>,
        partitions: impl IntoIterator<Item = PartitionId>,
    ) -> Result<(), RelationalExecutionDenialCause> {
        crate::execution::request_custody::check_request(execution)?;
        if let Some(resident) = &self.resident {
            resident.demand_regions_full(execution, partitions)?;
        } else if let Some(root) = self.basis.root() {
            root.demand_regions_full(execution, &self.symbols, partitions)?;
        }
        Ok(())
    }
}

/// The projection reads only the checked slot, after sparse discovery.
struct AdmittedAdjacencyRead;

impl SparseMissSink for AdmittedAdjacencyRead {
    fn sparse_miss(&self, _: PartitionId, _: bool, _: SparseNeed) {}
}
