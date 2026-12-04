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
        self.admit_cold_demand(execution, authority)?;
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
            Err(failure) => Err(self.latch_damage(failure)),
        }
    }

    /// Lazy single-record custody for point and small-kind reads on cold paged
    /// regions (`proofs/lean/lazy_cold_reopen/`).
    ///
    /// Serves from an already-resident `Head`/`Full` lease without I/O; when
    /// still `Cold` with paged head pages, faults ONLY the single `RegionHeadPage`
    /// containing `locus` instead of hydrating the whole partition.
    pub fn demand_record_lazy(
        self: &Arc<Self>,
        execution: &worth_execution::ExecutionRequest<'_, '_>,
        locus: RegionRecordLocus,
        limit: u64,
        authority: Option<&super::super::RelationalRegionKindAuthority>,
    ) -> Result<RegionRecordLease, Failure> {
        self.admit_cold_demand(execution, authority)?;
        let Some((source, cold)) = self.cold_paged_slot_source() else {
            return self
                .demand_head(execution, limit, authority)
                .map(RegionRecordLease::Region);
        };
        let is_unbound = self.working_set.get().is_none();
        if is_unbound {
            if let Some(cached) = self.slot_cache.get(locus) {
                return Ok(RegionRecordLease::Slot(cached));
            }
            // Competitive promotion: once distinct cold-slot misses reach half
            // the partition's page count, one whole `demand_head` is cheaper
            // than repeatedly re-decoding the same 32-slot pages.
            let promote_at = (cold.head_pages.pages.len() / 2).max(1);
            if self.slot_cache.len() >= promote_at {
                return self
                    .demand_head(execution, limit, authority)
                    .map(RegionRecordLease::Region);
            }
        }
        let Some(page) = cold.head_pages.page_for(locus.domain, locus.slot) else {
            return Ok(RegionRecordLease::Absent(self.partition_id));
        };
        let read = if is_unbound {
            cold.read_slot(&source, page, locus.slot, execution, limit)
                .map(|slot| slot.map(|resident| RelationalRegionSlotLease::charged(resident, None)))
        } else {
            self.read_charged_slot(cold, &source, page, locus.slot, execution, limit)
        };
        match read {
            Ok(Some(lease)) => {
                if is_unbound {
                    self.slot_cache.insert(locus, lease.clone());
                }
                Ok(RegionRecordLease::Slot(lease))
            }
            Ok(None) => Ok(RegionRecordLease::Absent(self.partition_id)),
            Err(failure) => Err(self.latch_damage(failure)),
        }
    }

    /// Returns the physical source and cold descriptor only when this cell is
    /// still `Cold` and backed by at least two `REG10` head pages (bound or
    /// unbound). Single-page partitions hydrate in one page read via `demand_head`.
    fn cold_paged_slot_source(
        &self,
    ) -> Option<(Arc<dyn RelationalDurableColdSource>, &RelationalColdRegion)> {
        let cold = self.backing.as_ref()?;
        if cold.head_pages.pages.len() <= 1 {
            return None;
        }
        let state = self
            .state
            .lock()
            .unwrap_or_else(|poisoned| poisoned.into_inner());
        if !matches!(**state, ResidencyState::Cold) {
            return None;
        }
        let source = state
            .physical
            .as_ref()
            .and_then(|physical| physical.source())
            .cloned()?;
        Some((source, cold))
    }

    /// Admits a cold demand: a live request, a cell `authority` admits and
    /// no latched damage.
    fn admit_cold_demand(
        &self,
        execution: &worth_execution::ExecutionRequest<'_, '_>,
        authority: Option<&super::super::RelationalRegionKindAuthority>,
    ) -> Result<(), Failure> {
        crate::execution::check_request(execution).map_err(Failure::Request)?;
        authority
            .map_or(Ok(()), |authority| authority.require_cell(self))
            .map_err(|cause| self.failure(cause))?;
        Ok(self.check_damage()?)
    }

    /// `failure`, latched as this region's damage when it proves damage here.
    fn latch_damage(&self, failure: Failure) -> Failure {
        if let Failure::StorageUnavailable(cause) = &failure
            && cause.cause.is_proven_damage()
            && cause.subject == RelationalStorageSubject::Region(self.partition_id)
        {
            let _ = self.damage.set(*cause);
        }
        failure
    }

    /// Sparse edit custody: `base`'s rows plus `rows`, with the summary and
    /// every page they lie in read under the fill ledger and verified, then
    /// charged at their resident bytes. `None` when the cell is resident or
    /// unbound, so its ordinary Head serves instead.
    pub fn demand_sparse(
        self: &Arc<Self>,
        execution: &worth_execution::ExecutionRequest<'_, '_>,
        base: Option<&crate::storage::residency::RelationalRegionSparseLease>,
        rows: &[(
            crate::storage::residency::chunked::slot_range::SlotDomain,
            u64,
        )],
        limit: u64,
        authority: Option<&super::super::RelationalRegionKindAuthority>,
    ) -> Result<Option<crate::storage::residency::RelationalRegionSparseLease>, Failure> {
        self.admit_cold_demand(execution, authority)?;
        let (Some(source), Some(binding), Some(cold)) = (
            self.cold_slot_source(),
            self.working_set.get(),
            self.backing.as_ref(),
        ) else {
            return Ok(None);
        };
        let exhausted = || Failure::StorageUnavailable(self.failure(Cause::MemoryExhausted));
        let held = |key: &(_, u64)| base.is_some_and(|lease| lease.image().pages.contains_key(key));
        let fill = rows
            .iter()
            .filter_map(|(domain, slot)| cold.head_pages.page_for(*domain, *slot))
            .map(|page| ((page.domain, page.first_slot), page.locator.length))
            .filter(|(key, _)| !held(key))
            .collect::<std::collections::BTreeMap<_, _>>()
            .into_values()
            .fold(base.map_or(cold.head.length, |_| 0), u64::saturating_add);
        let fill = binding
            .accountant
            .reserve_fill(fill)
            .map_err(|_| exhausted())?;
        let previous = base.map(|lease| lease.image());
        let read = cold.read_sparse(&source, previous, rows, execution, limit);
        let image = read.map_err(|failure| self.latch_damage(failure))?;
        drop(fill);
        // The new generation carries the predecessor custody for shared page
        // and summary bytes. Its decoded partition is a separate allocation.
        let page_bytes = image
            .pages
            .iter()
            .filter(|(key, _)| !held(key))
            .map(|(_, page)| page.len() as u64)
            .sum::<u64>();
        let summary_bytes = previous.map_or(image.summary.len() as u64, |_| 0);
        let bytes = partition_resident_bytes(&image.partition, image.required_symbols.capacity())
            .and_then(|bytes| bytes.checked_add(summary_bytes))
            .and_then(|bytes| bytes.checked_add(page_bytes))
            .ok_or_else(exhausted)?;
        let charge = binding
            .accountant
            .reserve(binding.pool, bytes, Arc::as_ptr(self))
            .map_err(|_| exhausted())?;
        self.mark_referenced();
        Ok(Some(
            crate::storage::residency::RelationalRegionSparseLease::charged(
                image,
                cold.head_pages.clone(),
                (cold.entity_slots, cold.relation_slots),
                (cold.chunks.entity_domain, cold.chunks.relation_domain),
                Some(charge),
                base.cloned(),
            ),
        ))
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
    partition_resident_bytes(&slot.partition, slot.required_symbols.capacity())?
        .checked_add(std::mem::size_of::<ResidentRegionSlot>() as u64)
}

/// The measured bytes of a partial partition and the symbols it names.
fn partition_resident_bytes(partition: &PartitionState, symbols: usize) -> Option<u64> {
    let inventory = partition.allocation_inventory().ok()?;
    [
        inventory.authoritative_bytes,
        inventory.diagnostic_bytes,
        inventory.retention_metadata_bytes,
        inventory.allocator_bookkeeping_bytes,
        inventory.optional_cache_bytes,
        (symbols * std::mem::size_of::<crate::symbols::data::Symbol>()) as u64,
    ]
    .into_iter()
    .try_fold(0_u64, u64::checked_add)
}
