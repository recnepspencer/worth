use std::{fmt, io};

use crate::physical_runtime::executor::RefusalDisposition;

/// A refusal from the named blob capability.
#[derive(Debug)]
pub enum BlobError {
    InvalidNamespace,
    ReservedNamespace,
    InvalidKey,
    MetadataLimitExceeded,
    PreconditionFailed,
    RangeOutOfBounds,
    ObjectTooLarge,
    StorageUnavailable,
    SourceRead(io::Error),
    UploadFailed,
}

impl BlobError {
    pub const fn disposition(&self) -> RefusalDisposition {
        match self {
            Self::InvalidNamespace
            | Self::ReservedNamespace
            | Self::InvalidKey
            | Self::MetadataLimitExceeded
            | Self::PreconditionFailed
            | Self::RangeOutOfBounds
            | Self::ObjectTooLarge
            | Self::SourceRead(_)
            | Self::UploadFailed => RefusalDisposition::PolicyOrBudgetDenied,
            Self::StorageUnavailable => RefusalDisposition::MediaOrIntegrityFault,
        }
    }
}

impl fmt::Display for BlobError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(match self {
            Self::InvalidNamespace => "invalid blob namespace",
            Self::ReservedNamespace => "blob namespace is reserved for WORTH",
            Self::InvalidKey => "invalid blob key",
            Self::MetadataLimitExceeded => "blob metadata exceeds its byte limit",
            Self::PreconditionFailed => "blob write precondition failed",
            Self::RangeOutOfBounds => "range is outside the blob",
            Self::ObjectTooLarge => "blob exceeds its supported size",
            Self::StorageUnavailable => "blob storage is unavailable",
            Self::SourceRead(_) => "could not read the upload source",
            Self::UploadFailed => "upload failed and cannot be committed",
        })
    }
}

impl std::error::Error for BlobError {
    fn source(&self) -> Option<&(dyn std::error::Error + 'static)> {
        match self {
            Self::SourceRead(error) => Some(error),
            _ => None,
        }
    }
}

impl From<BlobError> for io::Error {
    fn from(error: BlobError) -> Self {
        let kind = match error {
            BlobError::RangeOutOfBounds => io::ErrorKind::InvalidInput,
            _ => io::ErrorKind::Other,
        };
        Self::new(kind, error)
    }
}

impl From<worth_foundational::facade::BlobPutOptionsDenial> for BlobError {
    fn from(denial: worth_foundational::facade::BlobPutOptionsDenial) -> Self {
        use worth_foundational::facade::BlobPutOptionsDenial;
        match denial {
            BlobPutOptionsDenial::PreconditionFailed => Self::PreconditionFailed,
            BlobPutOptionsDenial::MetadataLimitExceeded => Self::MetadataLimitExceeded,
        }
    }
}
