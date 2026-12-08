#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum PhysicalVocabularyError {
    ZeroPhysicalIdentifier,
    InvalidFreeSpaceReuseAllocationClass,
}
