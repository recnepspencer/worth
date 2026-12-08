#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum PhysicalAlignmentSite {
    PageStart,
    FrameStart,
    SlotDirectoryOffset,
    ExtentStart,
    ManifestRecord,
}

impl PhysicalAlignmentSite {
    pub const fn required_for_physical_format() -> [Self; 5] {
        [
            Self::PageStart,
            Self::FrameStart,
            Self::SlotDirectoryOffset,
            Self::ExtentStart,
            Self::ManifestRecord,
        ]
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct PhysicalAlignmentClass {
    site: PhysicalAlignmentSite,
    bytes: u16,
}

impl PhysicalAlignmentClass {
    pub const fn page_start_4k() -> Self {
        Self::new(PhysicalAlignmentSite::PageStart, 4096)
    }

    pub const fn frame_start_8() -> Self {
        Self::new(PhysicalAlignmentSite::FrameStart, 8)
    }

    pub const fn slot_directory_offset_8() -> Self {
        Self::new(PhysicalAlignmentSite::SlotDirectoryOffset, 8)
    }

    pub const fn extent_start_4k() -> Self {
        Self::new(PhysicalAlignmentSite::ExtentStart, 4096)
    }

    pub const fn manifest_record_8() -> Self {
        Self::new(PhysicalAlignmentSite::ManifestRecord, 8)
    }

    pub(crate) const fn new(site: PhysicalAlignmentSite, bytes: u16) -> Self {
        Self { site, bytes }
    }

    pub const fn site(&self) -> PhysicalAlignmentSite {
        self.site
    }

    pub const fn bytes(&self) -> u16 {
        self.bytes
    }
}
