/// Process-local identity of a staged byte image.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct PhysicalResidentFrameGeneration(u64);

impl PhysicalResidentFrameGeneration {
    pub(crate) const FIRST: Self = Self(1);

    pub(crate) const fn checked_next(self) -> Option<Self> {
        match self.0.checked_add(1) {
            Some(next) => Some(Self(next)),
            None => None,
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum CleanFrameIntegrityValidationDenial {
    PoolClosed,
    FrameNotResident,
    FrameGenerationChanged,
    FrameBytesChanged,
    FrameDirty,
}
