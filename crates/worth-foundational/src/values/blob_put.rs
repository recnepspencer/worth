//! Portable inputs to a named blob upload.

use std::collections::BTreeMap;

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
    pub fn check(self, current: Option<BlobEtag>) -> Result<(), BlobPutOptionsDenial> {
        let matches = match self {
            Self::Always => true,
            Self::IfAbsent => current.is_none(),
            Self::IfEtagMatches(expected) => current == Some(expected),
        };
        matches
            .then_some(())
            .ok_or(BlobPutOptionsDenial::PreconditionFailed)
    }
}

#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct BlobPutOptions {
    pub content_type: Option<String>,
    pub metadata: BTreeMap<String, String>,
    pub precondition: BlobWritePrecondition,
}

impl BlobPutOptions {
    pub fn validate(&self) -> Result<(), BlobPutOptionsDenial> {
        let used = self.metadata.iter().fold(0_usize, |bytes, (key, value)| {
            bytes.saturating_add(key.len()).saturating_add(value.len())
        });
        if used > 8192 {
            return Err(BlobPutOptionsDenial::MetadataLimitExceeded);
        }
        Ok(())
    }
}

/// An upload option that a backing store cannot apply.
#[derive(Debug, Clone, Copy, Eq, PartialEq)]
pub enum BlobPutOptionsDenial {
    PreconditionFailed,
    MetadataLimitExceeded,
}

impl std::fmt::Display for BlobPutOptionsDenial {
    fn fmt(&self, formatter: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        formatter.write_str(match self {
            Self::PreconditionFailed => "blob write precondition failed",
            Self::MetadataLimitExceeded => "blob metadata exceeds its byte limit",
        })
    }
}

impl std::error::Error for BlobPutOptionsDenial {}
