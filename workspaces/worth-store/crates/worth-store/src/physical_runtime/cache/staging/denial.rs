use super::PhysicalResidencyPressureDenial;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum PhysicalResidencyDenial {
    WrongStore,
    FrameLargerThanResidentBudget,
    MetadataBudgetExceeded,
    Pressure(PhysicalResidencyPressureDenial),
    WriteBackExceedsDirtyPosture,
    WriteBackFrameNotDirty,
    WriteBackFrameAlreadyClaimed,
    /// A `WritebackFenceDrain` fences the frame's arena range.
    WriteBackRangeFenced,
    /// The frame or request names an arena generation that is no longer active.
    StaleArenaGeneration,
    WriteBackReceiptMismatch,
    CandidateCleanAuthorityMismatch,
    WritebackCleanAuthorityMismatch,
    AllocationFailed,
    AllocatorExceededReservation {
        requested: u64,
        actual: u64,
    },
    AllocationGrantMismatch,
    AllocationGrantResizeBelowActiveUse {
        requested: u64,
        active: u64,
    },
    DirtyGenerationCaptureSessionMismatch,
    DirtyGenerationExhausted,
    DirtyGenerationCaptureBudgetExceeded {
        required: u64,
        admitted: u64,
    },
    WritebackAllocationMismatch {
        granted: u64,
        required: u64,
    },
    CandidatePublicationActive,
    PoolClosed,
    EmptyCandidateBatch,
    CandidateCardinalityMismatch {
        declared: usize,
        provided: usize,
    },
    DuplicateCandidateIdentity,
    CandidateCoverageConflict,
    CandidateSequenceConflict,
    CompleteArtifactRequiresOffsetZero,
    ArtifactIdentityOccupied,
    FrameIdentityOccupied,
    FrameLengthMismatch,
    FrameNotDirty,
    FrameAlreadyResident,
    FrameNotResident,
    FramePinned,
    FrameDirty,
}
