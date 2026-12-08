mod candidate;
pub(super) mod candidate_allocation;
mod dirty;
mod frame;
mod writeback;

pub(crate) use candidate::{
    PhysicalCandidateBatchAdmission, PhysicalCandidateBatchReservation,
    PhysicalCandidateFrameReservation,
};
pub use dirty::DirtyPhysicalFrame;
pub use frame::PhysicalFrameLease;
pub use writeback::PhysicalWritebackClaim;
