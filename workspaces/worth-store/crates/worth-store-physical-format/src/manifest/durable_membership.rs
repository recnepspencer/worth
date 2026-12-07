use crate::{
    DurableFrameDenial, PageGenerationCell, PhysicalPageId, PhysicalRecordFormatDeclaration,
    SegmentGenerationCell,
};

pub const fn maximum_segment_manifest_pages(format: PhysicalRecordFormatDeclaration) -> u32 {
    let available = format.page_size().bytes() as usize
        - crate::record_framing::DURABLE_FRAME_HEADER_BYTES
        - 24;
    let pages = available / 40;
    if pages > u32::MAX as usize {
        u32::MAX
    } else {
        pages as u32
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct RecordSegmentPageManifestEntry {
    page: PageGenerationCell,
    data_segment: SegmentGenerationCell,
    data_page_count: u32,
    frame_index: u32,
}

impl RecordSegmentPageManifestEntry {
    pub const fn new(
        page: PageGenerationCell,
        data_segment: SegmentGenerationCell,
        data_page_count: u32,
        frame_index: u32,
    ) -> Option<Self> {
        if page.segment_id().get() != data_segment.segment_id().get()
            || data_page_count == 0
            || frame_index >= data_page_count
        {
            return None;
        }
        Some(Self {
            page,
            data_segment,
            data_page_count,
            frame_index,
        })
    }
    pub const fn page(self) -> PhysicalPageId {
        self.page.page_id()
    }
    pub const fn page_cell(self) -> PageGenerationCell {
        self.page
    }
    pub const fn page_generation(self) -> u64 {
        self.page.generation().get()
    }
    pub const fn data_segment_cell(self) -> SegmentGenerationCell {
        self.data_segment
    }
    pub const fn data_generation(self) -> u64 {
        self.data_segment.generation().get()
    }
    pub const fn data_page_count(self) -> u32 {
        self.data_page_count
    }
    pub const fn frame_index(self) -> u32 {
        self.frame_index
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum MembershipManifestDenial {
    Frame(DurableFrameDenial),
    Malformed,
    Limit,
    Reserved,
}
