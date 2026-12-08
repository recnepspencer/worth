use crate::application_home::storage::BlobError;
use crate::refusal_summary::{
    WorthQueryRefusalCategory as Category, WorthQueryRefusalSummary as Summary,
    WorthQueryUserFacingRefusal,
};
use worth_runtime_world::facade::BlobStageDenial;

/// Why a governed blob operation refused.
#[derive(Debug)]
pub enum BlobAccessDenial {
    StageDenied,
    StagingQuotaExceeded,
    StagedBlobUnavailable,
    FieldUnavailable,
    Store(BlobError),
}

impl From<BlobStageDenial> for BlobAccessDenial {
    fn from(denial: BlobStageDenial) -> Self {
        match denial {
            BlobStageDenial::QuotaExceeded => Self::StagingQuotaExceeded,
            BlobStageDenial::Unavailable => Self::StagedBlobUnavailable,
        }
    }
}

impl From<BlobError> for BlobAccessDenial {
    fn from(error: BlobError) -> Self {
        Self::Store(error)
    }
}

impl WorthQueryUserFacingRefusal for BlobAccessDenial {
    fn user_summary(&self) -> Summary {
        Summary::of(match self {
            Self::StageDenied => Category::PermissionDenied,
            Self::StagingQuotaExceeded => Category::Capacity,
            Self::StagedBlobUnavailable | Self::FieldUnavailable => Category::NotFound,
            Self::Store(_) => Category::Storage,
        })
    }
}
