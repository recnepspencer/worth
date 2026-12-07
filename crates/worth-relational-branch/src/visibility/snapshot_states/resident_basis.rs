//! Selected root and isolated dictionary custody for per-region read demands.
use crate::branch::root::projection::SnapshotProjectionRoot;
use crate::history::retention::VisibilitySnapshotBasis;
use crate::identity::data::{PartitionId, VersionId};
use crate::storage::residency::RelationalRegionHeadView;
use worth_relational_contracts::internal_port::ThreadSafeArc;
pub mod regions;
use regions::ReadRegionCustody;

/// Retains the exact selected root and one isolated persistent dictionary.
/// Residency is established per touched region by the operation's request.
/// This custody grants no claim that an untouched region is already Full.
#[derive(Clone, Debug)]
pub struct ResidentVisibilitySnapshotBasis {
    basis: VisibilitySnapshotBasis,
    symbols: crate::runtime::state::subsystems::services::symbol_table::RuntimeSymbolTable,
    regions: ThreadSafeArc<ReadRegionCustody>,
}
impl ResidentVisibilitySnapshotBasis {
    pub fn admit(
        basis: VisibilitySnapshotBasis,
        request: &worth_execution::ExecutionRequest<'_, '_>,
        symbols: &crate::runtime::state::subsystems::services::symbol_table::RuntimeSymbolTable,
    ) -> Result<Self, crate::execution::denial_cause::RelationalExecutionDenialCause> {
        crate::execution::request_custody::check_request(request)?;
        Ok(Self {
            basis,
            symbols: symbols.detached_owner_snapshot(),
            regions: ThreadSafeArc::new(ReadRegionCustody::default()),
        })
    }
    pub fn basis(&self) -> &VisibilitySnapshotBasis {
        &self.basis
    }
    /// One isolated dictionary owner per pin; projections retain its shared
    /// persistent maps instead of reconstructing all symbol entries per read.
    pub fn symbols(
        &self,
    ) -> &crate::runtime::state::subsystems::services::symbol_table::RuntimeSymbolTable {
        &self.symbols
    }
    pub fn projection_root(&self) -> SnapshotProjectionRoot<'_> {
        self.basis.projection_root()
    }
    pub fn version_id(&self) -> VersionId {
        self.basis.version_id()
    }
    pub fn branch_id(&self) -> &crate::history::data::BranchId {
        self.basis.branch_id()
    }
    pub fn head_region(&self, id: PartitionId) -> Option<RelationalRegionHeadView<'_>> {
        self.regions
            .has_head(id)
            .then(|| self.projection_root().accepted_head_region_view(id))
            .flatten()
    }
    pub fn full_partition(
        &self,
        id: PartitionId,
    ) -> Option<&crate::storage::overlay::PartitionState> {
        self.regions
            .has_full(id)
            .then(|| self.projection_root().accepted_full_region(id))
            .flatten()
    }
    pub fn demand_record_lazy(
        &self,
        request: &worth_execution::ExecutionRequest<'_, '_>,
        id: PartitionId,
        locus: crate::storage::residency::RegionRecordLocus,
    ) -> Result<
        Option<crate::storage::residency::RegionRecordLease>,
        crate::storage::residency::RelationalResidencyDemandFailure,
    > {
        use crate::storage::residency::RelationalResidencyDemandFailure as Failure;
        crate::execution::request_custody::check_request(request).map_err(Failure::Request)?;
        request.record_read_work(worth_execution::ReadWorkKind::RecordProbe);
        let Some(lease) = self
            .projection_root()
            .borrow_region_record_lazy(request, id, locus)?
        else {
            return Ok(None);
        };
        lease.admit_symbols(request, self.symbols())?;
        Ok(Some(lease))
    }

    pub fn demand_regions_head(
        &self,
        request: &worth_execution::ExecutionRequest<'_, '_>,
        ids: impl IntoIterator<Item = PartitionId>,
    ) -> Result<(), crate::storage::residency::RelationalResidencyDemandFailure> {
        use crate::storage::residency::RelationalResidencyDemandFailure as Failure;
        crate::execution::request_custody::check_request(request).map_err(Failure::Request)?;
        for id in ids {
            if self.regions.has_head(id) {
                continue;
            }
            if let Some(lease) = self.projection_root().demand_region_head(request, id)? {
                lease.admit_symbols(request, self.symbols())?;
                self.regions.retain_head(id, lease);
            }
        }
        Ok(())
    }
    pub fn demand_regions_full(
        &self,
        request: &worth_execution::ExecutionRequest<'_, '_>,
        ids: impl IntoIterator<Item = PartitionId>,
    ) -> Result<(), crate::storage::residency::RelationalResidencyDemandFailure> {
        use crate::storage::residency::RelationalResidencyDemandFailure as Failure;
        crate::execution::request_custody::check_request(request).map_err(Failure::Request)?;
        for id in ids {
            if self.regions.has_full(id) {
                continue;
            }
            if let Some(lease) = self.projection_root().demand_region_full(request, id)? {
                lease.admit_symbols(request, self.symbols())?;
                self.regions.retain_full(id, lease);
            }
        }
        Ok(())
    }
}
impl crate::storage::overlay::PartitionAccess for ResidentVisibilitySnapshotBasis {
    fn get_partition(&self, id: PartitionId) -> Option<&crate::storage::overlay::PartitionState> {
        self.full_partition(id)
    }
    fn probe_full_partition(
        &self,
        id: PartitionId,
    ) -> crate::storage::residency::PartitionProbe<'_> {
        use crate::storage::residency::{PartitionHeadProbe as Head, PartitionProbe as Full};
        if let Some(partition) = self.full_partition(id) {
            return Full::Resident(partition);
        }
        match crate::storage::overlay::CurrentPartitionAccess::probe_head_partition(
            &self.projection_root(),
            id,
        ) {
            Head::Absent => Full::Absent,
            _ => Full::Cold,
        }
    }
    fn demand_full_partition(
        &self,
        request: &worth_execution::ExecutionRequest<'_, '_>,
        id: PartitionId,
    ) -> Result<(), crate::storage::residency::RelationalResidencyDemandFailure> {
        self.demand_regions_full(request, [id])
    }
}

impl crate::storage::overlay::CurrentPartitionAccess for ResidentVisibilitySnapshotBasis {
    fn get_current_partition(&self, id: PartitionId) -> Option<RelationalRegionHeadView<'_>> {
        self.head_region(id)
    }
    fn probe_head_partition(
        &self,
        id: PartitionId,
    ) -> crate::storage::residency::PartitionHeadProbe<'_> {
        use crate::storage::residency::PartitionHeadProbe as Probe;
        if let Some(head) = self.head_region(id) {
            return Probe::Resident(head);
        }
        match crate::storage::overlay::CurrentPartitionAccess::probe_head_partition(
            &self.projection_root(),
            id,
        ) {
            Probe::Absent => Probe::Absent,
            _ => Probe::Cold,
        }
    }
    fn demand_head_partition(
        &self,
        request: &worth_execution::ExecutionRequest<'_, '_>,
        id: PartitionId,
    ) -> Result<(), crate::storage::residency::RelationalResidencyDemandFailure> {
        self.demand_regions_head(request, [id])
    }
    fn partition_ids(&self) -> Vec<PartitionId> {
        self.projection_root().partition_ids()
    }
    fn partition_ids_with_memory(
        &self,
        memory: &mut dyn crate::storage::overlay::PartitionIdMemory,
    ) -> Result<Vec<PartitionId>, crate::storage::overlay::PartitionIdsDenial> {
        crate::storage::overlay::CurrentPartitionAccess::partition_ids_with_memory(
            &self.projection_root(),
            memory,
        )
    }
    fn partition_ids_iter(&self) -> Box<dyn Iterator<Item = PartitionId> + '_> {
        Box::new(self.projection_root().partition_ids_iter())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn selected_basis_cannot_infallibly_become_resident_custody() {
        trait WithoutPromotion<A> {
            fn witness() {}
        }
        impl<T> WithoutPromotion<()> for T {}
        impl<T: Into<ResidentVisibilitySnapshotBasis>> WithoutPromotion<u8> for T {}
        let _ = <VisibilitySnapshotBasis as WithoutPromotion<_>>::witness;
        trait WithoutDefault<A> {
            fn witness() {}
        }
        impl<T> WithoutDefault<()> for T {}
        impl<T: Default> WithoutDefault<u8> for T {}
        let _ = <ResidentVisibilitySnapshotBasis as WithoutDefault<_>>::witness;
    }
}
