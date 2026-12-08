use std::collections::BTreeMap;
use std::ops::Range;

use worth_store_physical_format::PhysicalGeneration;

use super::{BlobError, BlobKey, BlobNamespace};

pub use worth_foundational::facade::{BlobEtag, BlobPutOptions, BlobWritePrecondition};

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct BlobHead {
    pub namespace: BlobNamespace,
    pub key: BlobKey,
    pub etag: BlobEtag,
    pub byte_len: u64,
    pub chunk_count: u32,
    pub chunk_size: u32,
    pub content_type: Option<String>,
    pub metadata: BTreeMap<String, String>,
    pub created_generation: PhysicalGeneration,
}

impl BlobHead {
    /// Admits the logical range and bounds the copy to the caller's buffer.
    pub fn range_for(&self, range: Range<u64>, capacity: usize) -> Result<Range<u64>, BlobError> {
        if range.start > range.end || range.end > self.byte_len {
            return Err(BlobError::RangeOutOfBounds);
        }
        Ok(range.start..range.end.min(range.start.saturating_add(capacity as u64)))
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct BlobListPage {
    pub items: Vec<BlobHead>,
    pub next_cursor: Option<BlobKey>,
}

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct BlobReclaimReport {
    pub reclaimed_chunks: u64,
    pub reclaimed_bytes: u64,
}
