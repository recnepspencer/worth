//! One original execution scope funds collection work and retained storage.
use super::{Cause, QueryPlanDenial};
use worth_execution::{ExecutionMemoryReservation, ExecutionRequest, MapKernelContext};

pub(super) struct Funding<'a, 'r, 's, 'stage, 'scope, 'admit> {
    pub request: &'a ExecutionRequest<'r, 's>,
    pub context: &'a mut MapKernelContext<'stage, 'scope>,
    pub admit: Option<&'admit mut dyn FnMut(u64) -> Result<(), Cause>>,
}

impl Funding<'_, '_, '_, '_, '_, '_> {
    pub fn work(&mut self, units: u64) -> Result<(), QueryPlanDenial> {
        if let Some(admit) = self.admit.as_mut() {
            admit(units)?;
        }
        worth_relational_contracts::internal_port::execution::request_stage::checkpoint(
            self.context,
            units,
        )
        .map_err(Cause::from)?;
        Ok(())
    }

    pub fn reserve(
        &self,
        bytes: u64,
    ) -> Result<Option<ExecutionMemoryReservation>, QueryPlanDenial> {
        self.request
            .reserve_retained_memory_in_stage(self.context, bytes)
            .map_err(|stop| Cause::from(stop).into())
    }

    pub fn grow(
        &self,
        memory: &mut Option<ExecutionMemoryReservation>,
        growth: usize,
    ) -> Result<(), QueryPlanDenial> {
        if let Some(memory) = memory {
            let bytes = memory
                .bytes()
                .checked_add(growth as u64)
                .ok_or(Cause::ChargedBytesOverflow)?;
            memory.resize(bytes).map_err(|denial| {
                worth_relational_contracts::internal_port::execution::denial::lease_denial(
                    worth_execution::LeaseDenial::MemoryExhausted(denial),
                )
            })?;
        }
        Ok(())
    }
}

pub(super) fn lookup_work(len: usize) -> u64 {
    // A B-tree node can probe up to eleven keys before descending.
    12 * u64::from(usize::BITS - len.max(1).leading_zeros())
}
