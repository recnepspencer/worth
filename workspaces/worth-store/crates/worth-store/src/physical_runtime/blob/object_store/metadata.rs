use std::collections::BTreeMap;
use std::ops::Range;

use worth_store_physical_format::PhysicalGeneration;

use super::{BlobError, BlobKey, BlobNamespace};

/// The SHA-256 digest of the complete object.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct BlobEtag([u8; 32]);

impl BlobEtag {
    pub const fn from_bytes(digest: [u8; 32]) -> Self {
        Self(digest)
    }

    pub const fn bytes(self) -> [u8; 32] {
        self.0
    }
}

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub enum BlobWritePrecondition {
    #[default]
    Always,
    IfAbsent,
    IfEtagMatches(BlobEtag),
}

impl BlobWritePrecondition {
    pub fn check(self, current: Option<BlobEtag>) -> Result<(), BlobError> {
        let matches = match self {
            Self::Always => true,
            Self::IfAbsent => current.is_none(),
            Self::IfEtagMatches(expected) => current == Some(expected),
        };
        matches.then_some(()).ok_or(BlobError::PreconditionFailed)
    }
}

#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct BlobPutOptions {
    pub content_type: Option<String>,
    pub metadata: BTreeMap<String, String>,
    pub precondition: BlobWritePrecondition,
}

impl BlobPutOptions {
    pub fn validate(&self) -> Result<(), BlobError> {
        let used = self.metadata.iter().fold(0_usize, |bytes, (key, value)| {
            bytes.saturating_add(key.len()).saturating_add(value.len())
        });
        if used > 8192 {
            return Err(BlobError::MetadataLimitExceeded);
        }
        Ok(())
    }
}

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
