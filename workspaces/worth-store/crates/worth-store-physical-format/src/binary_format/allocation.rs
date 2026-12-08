#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum AllocationClassKind {
    OrdinaryRecordPage,
    LargeRecordExtent,
    RootManifest,
    SegmentManifest,
    ExtentManifest,
    FreeSpaceMap,
}
