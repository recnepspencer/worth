//! Projection operation demands preserve the selected root and runtime dictionary.
use super::VisibilityProjectionView;
use crate::execution::denial_cause::RelationalExecutionDenialCause;
use crate::identity::data::PartitionId;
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
    /// cold and backed by `REG10` head pages, faults only the single page
    /// containing `locus` and admits its symbols.
    pub(crate) fn demand_exact_record_lazy(
        &self,
        execution: &worth_execution::ExecutionRequest<'_, '_>,
        partition: PartitionId,
        locus: crate::storage::residency::RegionRecordLocus,
    ) -> Result<Option<crate::storage::residency::RegionRecordLease>, RelationalExecutionDenialCause>
    {
        crate::execution::request_custody::check_request(execution)?;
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
