//! Preserve the request posture of backing and kernel refusals.

use std::error::Error;
use worth_execution::report::{DenialClass, Disposition, Reportable};
use worth_execution::{
    ExecutionAllocationDenial, ExecutionAllocationDenialClass, ExecutionOrderedMapDenial,
    ExecutionPhysicalAllocationDenialKind, ExecutionRequestArrayDenial, MapKernelStop,
    WorkCeilingDenial,
};

pub(crate) fn request_posture(cause: &WorkCeilingDenial) -> (DenialClass, Disposition) {
    (cause.denial_class(), cause.disposition())
}

pub(crate) fn kernel_stop_posture(cause: MapKernelStop) -> (DenialClass, Disposition) {
    request_posture(&WorkCeilingDenial::Stopped(cause))
}

pub(crate) fn allocation_posture(cause: &ExecutionAllocationDenial) -> (DenialClass, Disposition) {
    use ExecutionPhysicalAllocationDenialKind as Kind;
    match cause.classify() {
        ExecutionAllocationDenialClass::Request(request) => request_posture(&request),
        ExecutionAllocationDenialClass::Physical(Kind::Allocator | Kind::Layout) => {
            (DenialClass::Exhausted, Disposition::Final)
        }
        ExecutionAllocationDenialClass::Physical(
            Kind::CapacityMismatch
            | Kind::WriteBeyondReserved
            | Kind::UninitializedElement
            | Kind::IncompleteSeal,
        ) => (DenialClass::Defect, Disposition::Escalate),
    }
}

pub(crate) fn array_posture(cause: &ExecutionRequestArrayDenial) -> (DenialClass, Disposition) {
    match cause {
        ExecutionRequestArrayDenial::Request(request) => request_posture(request),
        ExecutionRequestArrayDenial::Allocation(allocation) => allocation_posture(allocation),
    }
}

pub(crate) fn array_source(cause: &ExecutionRequestArrayDenial) -> &(dyn Error + 'static) {
    match cause {
        ExecutionRequestArrayDenial::Request(request) => request,
        ExecutionRequestArrayDenial::Allocation(allocation) => allocation,
    }
}

pub(crate) fn ordered_posture(cause: &ExecutionOrderedMapDenial) -> (DenialClass, Disposition) {
    match cause {
        ExecutionOrderedMapDenial::Request(request) => request_posture(request),
        ExecutionOrderedMapDenial::Allocation(allocation) => allocation_posture(allocation),
        ExecutionOrderedMapDenial::CapacityOverflow => (DenialClass::Exhausted, Disposition::Final),
    }
}

pub(crate) fn ordered_source(cause: &ExecutionOrderedMapDenial) -> Option<&(dyn Error + 'static)> {
    match cause {
        ExecutionOrderedMapDenial::Request(request) => Some(request),
        ExecutionOrderedMapDenial::Allocation(allocation) => Some(allocation),
        ExecutionOrderedMapDenial::CapacityOverflow => None,
    }
}
