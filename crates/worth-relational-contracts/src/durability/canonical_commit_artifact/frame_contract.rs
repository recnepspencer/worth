//! Bounded reads for providers without length evidence and controlled-copy refusal.
use super::frame_refusal::RelationalCanonicalCommitArtifactFrameRefusal;
use crate::execution::denial_cause::RelationalExecutionDenialCause;

pub const MAXIMUM_UNDECLARED_FRAME_READ_BYTES: u64 = 256 << 20;

pub enum ControlledFrameCopyDenial {
    Frame(RelationalCanonicalCommitArtifactFrameRefusal),
    Request(RelationalExecutionDenialCause),
    Allocation(worth_execution::ExecutionAllocationDenial),
}
