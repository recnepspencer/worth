use worth_runtime_world::facade::BlobStageDenial;

use crate::{application_home::storage::BlobError, refusal_summary::WorthQueryUserFacingRefusal};

use super::BlobAccessDenial;

/// A refusal of a governed resumable upload operation.
#[derive(Debug)]
pub enum ResumableUploadDenial {
    Blob(BlobAccessDenial),
    Offset { current: u64 },
    Incomplete { current: u64 },
    Busy,
    TooLarge,
}

impl From<BlobAccessDenial> for ResumableUploadDenial {
    fn from(denial: BlobAccessDenial) -> Self {
        Self::Blob(denial)
    }
}

impl From<BlobError> for ResumableUploadDenial {
    fn from(denial: BlobError) -> Self {
        BlobAccessDenial::from(denial).into()
    }
}

impl From<BlobStageDenial> for ResumableUploadDenial {
    fn from(denial: BlobStageDenial) -> Self {
        BlobAccessDenial::from(denial).into()
    }
}

impl WorthQueryUserFacingRefusal for ResumableUploadDenial {
    fn user_summary(&self) -> crate::refusal_summary::WorthQueryRefusalSummary {
        use crate::refusal_summary::{
            WorthQueryRefusalCategory as Category, WorthQueryRefusalSummary as Summary,
        };
        match self {
            Self::Blob(denial) => denial.user_summary(),
            Self::Offset { .. } | Self::Incomplete { .. } | Self::Busy => {
                Summary::of(Category::Conflict)
            }
            Self::TooLarge => Summary::of(Category::Capacity),
        }
    }
}
