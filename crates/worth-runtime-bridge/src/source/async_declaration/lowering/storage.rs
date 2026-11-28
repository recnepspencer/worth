//! Original-request funding stays with the immutable lowering body.
use super::*;
use std::alloc::Layout;
use worth_execution::{
    ExecutionMemoryReservation, ExecutionRequest, LeaseDenial, WorkCeilingDenial,
};

pub(crate) struct OriginalLoweringStorage(Option<ExecutionMemoryReservation>);

impl OriginalLoweringStorage {
    pub(crate) fn reserve(execution: ExecutionRequest<'_, '_>) -> Result<Self, WorkCeilingDenial> {
        execution.reserve_retained_memory(Self::bytes()?).map(Self)
    }

    pub(crate) fn bytes() -> Result<u64, WorkCeilingDenial> {
        let overflow = || WorkCeilingDenial::Admission(LeaseDenial::ChargedBytesOverflow);
        let arc = |payload: Layout| {
            Layout::new::<[usize; 2]>()
                .extend(payload)
                .map(|(layout, _)| layout.pad_to_align().size())
                .map_err(|_| overflow())
        };
        let bytes = arc(Layout::new::<LoweringBodyStorage>())?;
        u64::try_from(bytes).map_err(|_| overflow())
    }
}

pub(super) struct LoweringBodyStorage {
    pub(super) descriptor: LoweredResourceDescriptor,
    _memory: Option<ExecutionMemoryReservation>,
}

impl LoweringBodyStorage {
    pub(super) fn retain(
        descriptor: LoweredResourceDescriptor,
        storage: Option<OriginalLoweringStorage>,
    ) -> Arc<Self> {
        Arc::new(Self {
            descriptor,
            _memory: storage.and_then(|held| held.0),
        })
    }
}
impl std::fmt::Debug for LoweringBodyStorage {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        self.descriptor.fmt(f)
    }
}
impl PartialEq for LoweringBodyStorage {
    fn eq(&self, other: &Self) -> bool {
        self.descriptor == other.descriptor
    }
}
impl Eq for LoweringBodyStorage {}
