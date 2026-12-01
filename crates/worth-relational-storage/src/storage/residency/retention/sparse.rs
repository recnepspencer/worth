//! Sparse edit custody in an operation's scope, beside (never in) its Head.
use super::{Failure, RelationalRegionRetention, ResidencyCustody};
use crate::storage::residency::cell::slot_demand::HeadAdmissionClass;
use crate::storage::residency::{RelationalRegionSparseLease, SparseNeed};

impl RelationalRegionRetention {
    /// The newest sparse lease this custody holds while it holds no Head or
    /// Full lease, which always answers instead.
    pub fn admitted_sparse_lease<'s>(
        &'s self,
        custody: impl Into<ResidencyCustody<'s>>,
    ) -> Option<&'s RelationalRegionSparseLease> {
        let slot = custody.into().existing(&self.cell)?;
        if slot.full.get().is_some() || slot.head.get().is_some() {
            return None;
        }
        slot.sparse.iter().rev().find_map(|lease| lease.get())
    }

    /// The newest sparse lease this custody ever admitted, even once a later
    /// whole-region need added a Head. Such a region skipped its mirror
    /// demand and publishes layered, whatever another custody warmed since.
    pub fn prepared_sparse_lease<'s>(
        &'s self,
        custody: impl Into<ResidencyCustody<'s>>,
    ) -> Option<&'s RelationalRegionSparseLease> {
        let slot = custody.into().existing(&self.cell)?;
        slot.sparse.iter().rev().find_map(|lease| lease.get())
    }

    /// Resolves a probe's needs. Without needs it starts sparse custody (the
    /// summary alone) for a cold region whose whole Head cannot be admitted;
    /// row needs add those rows in one new generation; a whole-region need
    /// (or exhausted generations) demands the whole Head, which refuses typed
    /// `MemoryExhausted` when it cannot fit.
    pub fn demand_sparse<'s>(
        &'s self,
        custody: impl Into<ResidencyCustody<'s>>,
        execution: &worth_execution::ExecutionRequest<'_, '_>,
        needs: &[SparseNeed],
        limit: u64,
    ) -> Result<(), Failure> {
        let custody = custody.into();
        let slot = custody.slot(&self.cell);
        if slot.full.get().is_some() || slot.head.get().is_some() {
            return Ok(());
        }
        let current = slot.sparse.iter().rev().find_map(|lease| lease.get());
        let whole = || self.demand_head(custody, execution, limit).map(drop);
        if needs.contains(&SparseNeed::Whole) {
            return whole();
        }
        let rows = needs
            .iter()
            .filter_map(|need| match need {
                SparseNeed::Slot(domain, slot) => Some((*domain, *slot)),
                SparseNeed::Whole => None,
            })
            .filter(|(domain, slot)| !current.is_some_and(|lease| lease.holds_slot(*domain, *slot)))
            .collect::<Vec<_>>();
        match (current, rows.is_empty()) {
            (Some(_), true) => return Ok(()),
            (None, true) if self.cell.head_admission_class() == HeadAdmissionClass::Whole => {
                // The estimate admitted a whole load the measured image may
                // not fit; an edit then needs only the rows it reads.
                match whole() {
                    Err(Failure::StorageUnavailable(failure))
                        if failure.cause == crate::storage::data::RelationalStorageUnavailableCause::MemoryExhausted => {}
                    answer => return answer,
                }
            }
            _ => {}
        }
        let Some(next) = slot.sparse.iter().find(|lease| lease.get().is_none()) else {
            return whole();
        };
        let (cell, authority) = (&self.cell, self.authority.as_deref());
        match cell.demand_sparse(execution, current, &rows, limit, authority)? {
            Some(lease) => {
                let _ = next.set(lease);
                Ok(())
            }
            // The cell is resident (or unbound): its ordinary Head serves.
            None => whole(),
        }
    }
}
