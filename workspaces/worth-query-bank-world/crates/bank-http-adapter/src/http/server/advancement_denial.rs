use crate::{BankHttpDenial, BankHttpDenialKind as Kind, BankHttpNextAction as Next};

// Reuse the existing execution projection; this slice adds custody, not new
// HTTP outcome categories.
pub(super) fn advancement(
    denial: worth_query_host::facade::application_contribution::WorthQueryAdvancementDenial,
) -> BankHttpDenial {
    use worth_query_host::facade::application_contribution::WorthQueryAdvancementDenial as Denial;
    match denial {
        Denial::Resource(cause) => super::mutation_application::execution_resource(cause),
        Denial::Interrupted(_) => super::operator_denial::denial(&denial),
        Denial::NestedOpening => BankHttpDenial::new(Kind::InternalDenied, Next::ContactOperator),
        Denial::NestedStopped | Denial::Panicked => {
            BankHttpDenial::new(Kind::InternalDenied, Next::None)
        }
    }
}

// Construction and admitted decoding share the native request refusal projection.
pub(super) fn request(
    cause: worth_query_host::facade::runtime::WorkCeilingDenial,
) -> BankHttpDenial {
    use worth_query_host::facade::runtime::{
        LeaseDenial, MapKernelStop, MemoryLimitLevel, WorkCeilingDenial as Request,
    };
    match cause {
        Request::Stopped(MapKernelStop::Cancelled | MapKernelStop::DeadlineElapsed) => {
            super::operator_denial::denial(&cause)
        }
        Request::Admission(LeaseDenial::MemoryExhausted(limit)) => match limit {
            worth_query_host::facade::runtime::MemoryLimitDenial::CounterOverflow { .. } => {
                operator_denial()
            }
            worth_query_host::facade::runtime::MemoryLimitDenial::Capacity { level, .. } => {
                match level {
                    MemoryLimitLevel::Process => {
                        BankHttpDenial::new(Kind::Unavailable, Next::Retry)
                    }
                    MemoryLimitLevel::Policy { .. } | MemoryLimitLevel::Declared => {
                        BankHttpDenial::new(Kind::ResourceExhausted, Next::NarrowRequest)
                    }
                }
            }
        },
        Request::Admission(
            LeaseDenial::WorkerLimitExceedsParent
            | LeaseDenial::MemoryLimitExceedsParent
            | LeaseDenial::WorkLimitExceedsParent
            | LeaseDenial::ChargedBytesOverflow
            | LeaseDenial::UnrelatedNestedLease
            | LeaseDenial::NoActiveExecutionScope
            | LeaseDenial::EquivalenceContractUnavailable,
        )
        | Request::Stopped(
            MapKernelStop::WorkCounterOverflow
            | MapKernelStop::AccountingUnavailable
            | MapKernelStop::WorkCeiling
            | MapKernelStop::NestedStopped,
        )
        | Request::Panicked => operator_denial(),
    }
}

pub(super) fn physical_allocation(
    cause: worth_query_host::facade::runtime::ExecutionPhysicalAllocationDenialKind,
) -> BankHttpDenial {
    super::operator_denial::denial(&cause)
}

fn operator_denial() -> BankHttpDenial {
    BankHttpDenial::new(Kind::InternalDenied, Next::ContactOperator)
}

#[cfg(test)]
mod tests;
