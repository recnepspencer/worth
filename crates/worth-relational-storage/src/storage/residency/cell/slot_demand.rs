//! Slot-scoped Head demand: a point read of a cold region whose whole Head
//! cannot be admitted under its pool reads one head page and charges one row.
use super::*;
use crate::storage::data::region_head_pages::RegionHeadPageRef;
use crate::storage::residency::slot_lease::{
    RegionRecordLease, RegionRecordLocus, RelationalRegionSlotLease, ResidentRegionSlot,
};
use crate::storage::residency::working_set::{ResidencyLevelKind, ResidencyPoolKind};
use worth_relational_contracts::internal_port::storage::data::storage_unavailable::RelationalStorageUnavailableCauseOwnerPort as _;

/// Whether a cold region's whole Head fits the cell's pool and fill ledger.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum HeadAdmissionClass {
    /// Warm the whole Head, as every other demand does.
    Whole,
    /// The whole Head cannot be admitted: serve point reads by slot.
    SlotScoped,
}

impl RelationalRegionResidency {
    /// Unbound or unbacked cells always admit whole; a bound cold cell is
    /// slot-scoped when its whole Head exceeds the fill ledger or its
    /// estimated resident bytes exceed its pool ceiling.
    pub fn head_admission_class(&self) -> HeadAdmissionClass {
        let (Some(binding), Some(cold)) = (self.working_set.get(), self.backing.as_ref()) else {
            return HeadAdmissionClass::Whole;
        };
        let budget = binding.accountant.budget();
        let encoded = cold.head_encoded_bytes();
        let resident = binding
            .accountant
            .estimate(ResidencyLevelKind::Head, encoded);
        let ceiling = match binding.pool {
            ResidencyPoolKind::Head => budget.head_working_set_bytes,
            ResidencyPoolKind::Historical => budget.historical_working_set_bytes,
        };
        if encoded <= budget.max_in_flight_fill_bytes && resident <= ceiling {
            HeadAdmissionClass::Whole
        } else {
            HeadAdmissionClass::SlotScoped
        }
    }

    /// Point-read custody for one record. A resident cell, or a cold cell
    /// whose whole Head fits, serves through its ordinary Head lease.
    pub fn demand_record(
        self: &Arc<Self>,
        execution: &worth_execution::ExecutionRequest<'_, '_>,
        locus: RegionRecordLocus,
        limit: u64,
        authority: Option<&super::super::RelationalRegionKindAuthority>,
    ) -> Result<RegionRecordLease, Failure> {
        crate::execution::check_request(execution).map_err(Failure::Request)?;
        if let Some(authority) = authority {
            authority
                .require_cell(self)
                .map_err(|cause| self.failure(cause))?;
        }
        self.check_damage()?;
        let source = match (self.cold_slot_source(), self.head_admission_class()) {
            (Some(source), HeadAdmissionClass::SlotScoped) => source,
            (cold_source, _) => {
                match (self.demand_head(execution, limit, authority), cold_source) {
                    (Ok(lease), _) => return Ok(RegionRecordLease::Region(lease)),
                    // The estimate admitted a whole load the measured image could
                    // not fit; a point read needs only its slot.
                    (Err(Failure::StorageUnavailable(failure)), Some(source))
                        if failure.cause == Cause::MemoryExhausted =>
                    {
                        source
                    }
                    (Err(failure), _) => return Err(failure),
                }
            }
        };
        let cold = self
            .backing
            .as_ref()
            .ok_or_else(|| self.failure(Cause::SourceUnavailable))?;
        let Some(page) = cold.head_pages.page_for(locus.domain, locus.slot) else {
            return Ok(RegionRecordLease::Absent(self.partition_id));
        };
        match self.read_charged_slot(cold, &source, page, locus.slot, execution, limit) {
            Ok(Some(lease)) => Ok(RegionRecordLease::Slot(lease)),
            Ok(None) => Ok(RegionRecordLease::Absent(self.partition_id)),
            Err(Failure::StorageUnavailable(failure)) => {
                if failure.cause.is_proven_damage()
                    && failure.subject == RelationalStorageSubject::Region(self.partition_id)
                {
                    let _ = self.damage.set(failure);
                }
                Err(Failure::StorageUnavailable(failure))
            }
            Err(other) => Err(other),
        }
    }

    /// The source of a still-cold, bound cell; `None` once any level is resident.
    fn cold_slot_source(&self) -> Option<Arc<dyn RelationalDurableColdSource>> {
        let state = self
            .state
            .lock()
            .unwrap_or_else(|poisoned| poisoned.into_inner());
        if !matches!(**state, ResidencyState::Cold) || self.working_set.get().is_none() {
            return None;
        }
        state
            .physical
            .as_ref()
            .and_then(|physical| physical.source())
            .cloned()
    }

    /// Reserves the page's fill bytes, decodes the row, then charges exactly
    /// its resident bytes to the cell's pool before handing out custody.
    fn read_charged_slot(
        &self,
        cold: &RelationalColdRegion,
        source: &Arc<dyn RelationalDurableColdSource>,
        page: &RegionHeadPageRef,
        slot: u64,
        execution: &worth_execution::ExecutionRequest<'_, '_>,
        limit: u64,
    ) -> Result<Option<RelationalRegionSlotLease>, Failure> {
        let exhausted = || Failure::StorageUnavailable(self.failure(Cause::MemoryExhausted));
        let binding = self
            .working_set
            .get()
            .ok_or_else(|| self.failure(Cause::SourceUnavailable))?;
        let fill = binding
            .accountant
            .reserve_fill(page.locator.length)
            .map_err(|_| exhausted())?;
        let Some(resident) = cold.read_slot(source, page, slot, execution, limit)? else {
            return Ok(None);
        };
        drop(fill);
        let bytes = slot_resident_bytes(&resident).ok_or_else(exhausted)?;
        let charge = binding
            .accountant
            .reserve(binding.pool, bytes, self)
            .map_err(|_| exhausted())?;
        self.mark_referenced();
        Ok(Some(RelationalRegionSlotLease::charged(
            resident,
            Some(charge),
        )))
    }
}

/// The measured resident bytes of one decoded slot, as a region is measured.
fn slot_resident_bytes(slot: &ResidentRegionSlot) -> Option<u64> {
    let inventory = slot.partition.allocation_inventory().ok()?;
    [
        inventory.authoritative_bytes,
        inventory.diagnostic_bytes,
        inventory.retention_metadata_bytes,
        inventory.allocator_bookkeeping_bytes,
        inventory.optional_cache_bytes,
        (slot.required_symbols.capacity() * std::mem::size_of::<crate::symbols::data::Symbol>())
            as u64,
        std::mem::size_of::<ResidentRegionSlot>() as u64,
    ]
    .into_iter()
    .try_fold(0_u64, u64::checked_add)
}
