//! Fixed cold envelope allocation funding shared with its real weak observers.
use super::CanonicalCommitEnvelope;
use std::{alloc::Layout, fmt};
use worth_execution::ExecutionMemoryReservation;

pub struct CanonicalEnvelopeControlAllocation {
    // No body, source or runtime edge: this ticket cannot keep payload alive.
    memory: ExecutionMemoryReservation,
}
impl CanonicalEnvelopeControlAllocation {
    /// Both concrete Arc layouts use the pinned SDK's checked header convention.
    pub fn allocation_bytes() -> Option<u64> {
        arc_bytes::<CanonicalCommitEnvelope>()?.checked_add(arc_bytes::<Self>()?)
    }
    pub fn from_reserved(memory: ExecutionMemoryReservation) -> Self {
        Self { memory }
    }
}
impl fmt::Debug for CanonicalEnvelopeControlAllocation {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("CanonicalEnvelopeControlAllocation")
            .field("reserved_bytes", &self.memory.bytes())
            .finish()
    }
}
fn arc_bytes<T>() -> Option<u64> {
    let layout = worth_foundational::allocation_layout::arc_layout(Layout::new::<T>()).ok()?;
    u64::try_from(layout.size()).ok()
}
