//! Component-branch custody a close hands back to the owners that created it.
use super::RuntimeWorldCloseDenial as Denial;
use crate::branch::{OwnerCreatedComponentCustodyRegistry, OwnerRetirementWork};
use worth_execution::{ExecutionMemoryReservation, ExecutionRequest};

/// Where a memory-only World puts its remaining custody when it closes.
///
/// Its storage is funded before the close seals the owner, so a record is never
/// removed from the registry without somewhere to go. A durable owner hands
/// nothing back: its World artifact keeps the records and reopen readmits them.
#[derive(Debug, Default)]
pub(super) struct HandedBackCustody {
    work: Vec<OwnerRetirementWork>,
    hands_back: bool,
    _funding: Option<ExecutionMemoryReservation>,
}

impl HandedBackCustody {
    pub(super) fn prepare(
        request: &ExecutionRequest<'_, '_>,
        custody: &OwnerCreatedComponentCustodyRegistry,
        durable: bool,
    ) -> Result<Self, Denial> {
        if durable {
            return Ok(Self::default());
        }
        let count = custody.try_installed_len().map_err(|_| Denial::Busy)?;
        let bytes = count
            .checked_mul(std::mem::size_of::<OwnerRetirementWork>())
            .and_then(|bytes| u64::try_from(bytes).ok())
            .ok_or(Denial::ReportAllocationFailed)?;
        let funding = request
            .reserve_retained_memory(bytes)
            .map_err(Denial::Execution)?;
        let mut work = Vec::new();
        work.try_reserve_exact(count)
            .map_err(|_| Denial::ReportAllocationFailed)?;
        Ok(Self {
            work,
            hands_back: true,
            _funding: funding,
        })
    }

    /// A fork that completed between preparation and the final gates would
    /// outgrow the funded storage.
    pub(super) fn validate(
        &self,
        custody: &OwnerCreatedComponentCustodyRegistry,
    ) -> Result<(), Denial> {
        if self.hands_back
            && custody.try_installed_len().map_err(|_| Denial::Busy)? > self.work.capacity()
        {
            return Err(Denial::PublicationFrontierChanged);
        }
        Ok(())
    }

    /// Runs once every product head is released, so nothing still serves the
    /// branches being handed back.
    pub(super) fn drain(
        &mut self,
        custody: &OwnerCreatedComponentCustodyRegistry,
    ) -> Result<(), Denial> {
        if !self.hands_back {
            return Ok(());
        }
        custody
            .try_drain_closing_work_into(&mut self.work)
            .map_err(|_| Denial::Busy)
    }

    pub(super) fn work(&self) -> &[OwnerRetirementWork] {
        &self.work
    }
}
