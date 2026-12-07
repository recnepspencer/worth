use crate::wal::WalArtifactStoreDenial;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct WalActiveTailInspectionFailure {
    denial: WalActiveTailInspectionDenial,
    frames_scanned: u64,
    offset: u64,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum WalActiveTailInspectionDenial {
    Artifact(WalArtifactStoreDenial),
    FrameLimitExceeded { observed: u64, admitted: u64 },
}

impl WalActiveTailInspectionFailure {
    pub(super) const fn artifact(
        denial: WalArtifactStoreDenial,
        frames_scanned: u64,
        offset: usize,
    ) -> Self {
        Self {
            denial: WalActiveTailInspectionDenial::Artifact(denial),
            frames_scanned,
            offset: offset as u64,
        }
    }

    pub(super) const fn frame_limit(observed: u64, admitted: u64, offset: usize) -> Self {
        Self {
            denial: WalActiveTailInspectionDenial::FrameLimitExceeded { observed, admitted },
            frames_scanned: observed,
            offset: offset as u64,
        }
    }

    pub const fn denial(self) -> WalActiveTailInspectionDenial {
        self.denial
    }

    pub const fn frames_scanned(self) -> u64 {
        self.frames_scanned
    }

    /// Start of the refused frame, in bytes from the start of the segment.
    pub const fn offset(self) -> u64 {
        self.offset
    }
}
