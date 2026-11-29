use super::super::LeaseDenial;
use crate::{MapKernelStop, WorkCeilingDenial};

/// The request or physical boundary that refused a fixed payload backing.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum ExecutionAllocationDenialKind {
    Layout,
    Lease(LeaseDenial),
    Cancelled,
    DeadlineElapsed,
    Allocator,
    CapacityMismatch,
    WriteBeyondReserved,
    UninitializedElement,
    IncompleteSeal,
}

/// A machine or layout refusal, independent of request admission and control.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ExecutionPhysicalAllocationDenialKind {
    /// The requested payload has no representable layout.
    Layout,
    /// The allocator refused the checked payload layout.
    Allocator,
    /// The backing capacity differs from the reserved capacity.
    CapacityMismatch,
    /// A write exceeded the reserved payload.
    WriteBeyondReserved,
    /// Replacement addressed a cell outside the initialized prefix.
    UninitializedElement,
    /// Sealing encountered an incomplete payload.
    IncompleteSeal,
}

/// The owner's separation of request causes from physical allocation refusals.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ExecutionAllocationDenialClass {
    /// The request's lease or control refused allocation.
    Request(WorkCeilingDenial),
    /// The machine or layout refused allocation.
    Physical(ExecutionPhysicalAllocationDenialKind),
}

impl ExecutionAllocationDenialKind {
    /// Classify once at the owner; new raw kinds must declare their cause.
    pub fn classify(self) -> ExecutionAllocationDenialClass {
        use ExecutionAllocationDenialClass::{Physical, Request};
        use ExecutionPhysicalAllocationDenialKind as PhysicalKind;
        match self {
            Self::Layout => Physical(PhysicalKind::Layout),
            Self::Lease(denial) => Request(WorkCeilingDenial::Admission(denial)),
            Self::Cancelled => Request(WorkCeilingDenial::Stopped(MapKernelStop::Cancelled)),
            Self::DeadlineElapsed => {
                Request(WorkCeilingDenial::Stopped(MapKernelStop::DeadlineElapsed))
            }
            Self::Allocator => Physical(PhysicalKind::Allocator),
            Self::CapacityMismatch => Physical(PhysicalKind::CapacityMismatch),
            Self::WriteBeyondReserved => Physical(PhysicalKind::WriteBeyondReserved),
            Self::UninitializedElement => Physical(PhysicalKind::UninitializedElement),
            Self::IncompleteSeal => Physical(PhysicalKind::IncompleteSeal),
        }
    }
}

/// Owner-produced refusal; a quote exists after an explicit payload byte bound
/// or a physical backing layout has been checked.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ExecutionAllocationDenial {
    kind: ExecutionAllocationDenialKind,
    requested_payload_bytes: Option<u64>,
}

impl ExecutionAllocationDenial {
    pub(in super::super) fn new(kind: ExecutionAllocationDenialKind, quote: Option<u64>) -> Self {
        Self {
            kind,
            requested_payload_bytes: quote,
        }
    }
    #[cfg(test)]
    pub(crate) fn kind(&self) -> ExecutionAllocationDenialKind {
        self.kind
    }
    /// Separate the request cause from a physical refusal through the owner.
    pub fn classify(&self) -> ExecutionAllocationDenialClass {
        self.kind.classify()
    }
    pub fn requested_payload_bytes(&self) -> Option<u64> {
        self.requested_payload_bytes
    }
}

impl From<crate::MemoryLimitDenial> for ExecutionAllocationDenial {
    fn from(cause: crate::MemoryLimitDenial) -> Self {
        Self::new(
            ExecutionAllocationDenialKind::Lease(LeaseDenial::MemoryExhausted(cause)),
            Some(match cause {
                crate::MemoryLimitDenial::Capacity { requested, .. }
                | crate::MemoryLimitDenial::CounterOverflow { requested, .. } => requested,
            }),
        )
    }
}

impl crate::ChargedBytes for ExecutionAllocationDenial {
    fn additional_charged_bytes(&self) -> u64 {
        let Self {
            kind,
            requested_payload_bytes,
        } = self;
        fn inline<T: Copy>(_: &T) {}
        inline(kind);
        inline(requested_payload_bytes);
        0
    }
}

use crate::report::{DenialClass, Disposition, ReportCode, Reportable, RetryHint};

impl ExecutionPhysicalAllocationDenialKind {
    fn posture(self) -> (DenialClass, Disposition) {
        match self {
            Self::Allocator => (
                DenialClass::Unavailable,
                Disposition::Retry(RetryHint::AfterBackoff),
            ),
            Self::Layout
            | Self::CapacityMismatch
            | Self::WriteBeyondReserved
            | Self::UninitializedElement
            | Self::IncompleteSeal => (DenialClass::Defect, Disposition::Escalate),
        }
    }
}

impl Reportable for ExecutionPhysicalAllocationDenialKind {
    fn denial_class(&self) -> DenialClass {
        self.posture().0
    }
    fn disposition(&self) -> Disposition {
        self.posture().1
    }
    fn report_code(&self) -> ReportCode {
        ReportCode::new("execution.allocation.physical").expect("static report code")
    }
    fn diagnostic_summary(&self) -> &'static str {
        "Physical backing refused the allocation."
    }
}

impl std::fmt::Display for ExecutionPhysicalAllocationDenialKind {
    fn fmt(&self, formatter: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        formatter.write_str(self.diagnostic_summary())
    }
}

impl std::error::Error for ExecutionPhysicalAllocationDenialKind {}

impl Reportable for ExecutionAllocationDenial {
    fn denial_class(&self) -> DenialClass {
        match self.classify() {
            ExecutionAllocationDenialClass::Request(cause) => cause.denial_class(),
            ExecutionAllocationDenialClass::Physical(cause) => cause.denial_class(),
        }
    }

    fn disposition(&self) -> Disposition {
        match self.classify() {
            ExecutionAllocationDenialClass::Request(cause) => cause.disposition(),
            ExecutionAllocationDenialClass::Physical(cause) => cause.disposition(),
        }
    }

    fn report_code(&self) -> ReportCode {
        ReportCode::new("execution.allocation").expect("static report code")
    }

    fn diagnostic_summary(&self) -> &'static str {
        "Execution refused the backing allocation."
    }
}

impl std::fmt::Display for ExecutionAllocationDenial {
    fn fmt(&self, formatter: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        formatter.write_str(self.diagnostic_summary())
    }
}

impl std::error::Error for ExecutionAllocationDenial {
    fn source(&self) -> Option<&(dyn std::error::Error + 'static)> {
        match &self.kind {
            ExecutionAllocationDenialKind::Lease(cause) => Some(cause),
            _ => None,
        }
    }
}

#[cfg(test)]
mod tests;
