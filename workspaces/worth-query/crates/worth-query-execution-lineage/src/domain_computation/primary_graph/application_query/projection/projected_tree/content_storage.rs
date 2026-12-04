//! Physical scratch faults are descriptive; the original caller owns refusal.
use worth_execution::ExecutionMemoryReservation;
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum ProjectionContentStorageFault {
    CapacityOverflow,
    AllocationFailed,
}
pub struct ContentScratch<'a> {
    pub frames: &'a mut dyn FnMut(
        &worth_relational::facade::content::RelationalContentFrame,
        &worth_relational::facade::content::RelationalContentFrame,
    ) -> Result<bool, ()>,
    pub reserve: &'a mut dyn FnMut(u64) -> Result<Option<ExecutionMemoryReservation>, ()>,
    pub fault: &'a mut dyn FnMut(
        worth_query_execution_contracts::facade::ProjectionContentComparisonFault,
    ),
}

impl ProjectionContentStorageFault {
    pub fn into_native(
        self,
    ) -> worth_relational::facade::transactions::RelationalExecutionDenialCause {
        use worth_relational::facade::transactions::RelationalExecutionDenialCause as Native;
        match self {
            Self::CapacityOverflow => Native::ChargedBytesOverflow,
            Self::AllocationFailed => Native::AllocationFailed,
        }
    }
}
