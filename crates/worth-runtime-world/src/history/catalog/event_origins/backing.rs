//! The original request funds each origin set and the memo rows that hold it.
use std::collections::BTreeSet;

use worth_execution::{
    ExecutionAllocationDenialClass, ExecutionMemoryReservation, ExecutionOrderedMapDenial,
    ExecutionRequest, LeaseDenial, WorkCeilingDenial,
};

use super::Denial;
use crate::history::catalog::CompositeHistoryCatalogDenial::{
    ArithmeticOverflow, InspectionBackingUnavailable, InspectionRequest,
};

#[derive(Default)]
pub(in crate::history::catalog) struct OriginSet {
    pub(in crate::history::catalog) rows: BTreeSet<u64>,
    memory: Option<ExecutionMemoryReservation>,
    capacity: usize,
}

impl OriginSet {
    pub(super) fn insert(
        &mut self,
        execution: ExecutionRequest<'_, '_>,
        ordinal: u64,
    ) -> Result<(), Denial> {
        if self.rows.len() == self.capacity && !self.rows.contains(&ordinal) {
            let capacity = self.capacity.saturating_mul(2).max(4);
            // Quote one full B-tree leaf and its links per four new keys.
            let bytes = (capacity as u64).saturating_mul(64);
            match &mut self.memory {
                Some(memory) => memory.resize(bytes).map_err(|cause| {
                    InspectionRequest(WorkCeilingDenial::Admission(LeaseDenial::MemoryExhausted(
                        cause,
                    )))
                })?,
                None => {
                    self.memory = execution
                        .reserve_retained_memory(bytes)
                        .map_err(InspectionRequest)?
                }
            }
            self.capacity = capacity;
        }
        self.rows.insert(ordinal);
        Ok(())
    }

    pub(super) fn extend(
        &mut self,
        execution: ExecutionRequest<'_, '_>,
        ordinals: impl IntoIterator<Item = u64>,
    ) -> Result<(), Denial> {
        for ordinal in ordinals {
            self.insert(execution, ordinal)?;
        }
        Ok(())
    }
}

pub(super) fn map_denial(cause: ExecutionOrderedMapDenial) -> Denial {
    match cause {
        ExecutionOrderedMapDenial::Request(cause) => InspectionRequest(cause).into(),
        ExecutionOrderedMapDenial::CapacityOverflow => ArithmeticOverflow.into(),
        ExecutionOrderedMapDenial::Allocation(cause) => match cause.classify() {
            ExecutionAllocationDenialClass::Request(cause) => InspectionRequest(cause).into(),
            _ => InspectionBackingUnavailable.into(),
        },
    }
}
