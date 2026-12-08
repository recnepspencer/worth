use std::collections::TryReserveError;
use std::error::Error;
use std::fmt::{self, Display, Formatter};
use std::io;

use worth_store_physical_format::ExtentAllocationGeneration;

use super::super::executor::RefusalDisposition;

#[derive(Debug)]
pub(in crate::physical_runtime) enum FrameCacheDenial {
    Closed,
    GenerationMismatch {
        current: ExtentAllocationGeneration,
        requested: ExtentAllocationGeneration,
    },
    ExceedsShardCapacity {
        capacity_bytes: usize,
        requested_bytes: usize,
    },
    CapacityPinned {
        capacity_bytes: usize,
        pinned_bytes: usize,
        requested_bytes: usize,
    },
    CapacityReserved {
        capacity_bytes: usize,
        reserved_bytes: usize,
        requested_bytes: usize,
    },
    LoadInProgress,
    InvalidatedDuringLoad,
    AllocationFailed(TryReserveError),
    LoadFailed(io::Error),
}

impl FrameCacheDenial {
    pub(in crate::physical_runtime) const fn disposition(&self) -> RefusalDisposition {
        match self {
            Self::Closed => RefusalDisposition::CancelledOrShuttingDown,
            Self::GenerationMismatch { .. }
            | Self::LoadInProgress
            | Self::InvalidatedDuringLoad
            | Self::CapacityReserved { .. } => RefusalDisposition::RetryableBeforeEffects,
            Self::ExceedsShardCapacity { .. }
            | Self::CapacityPinned { .. }
            | Self::AllocationFailed(_) => RefusalDisposition::PolicyOrBudgetDenied,
            Self::LoadFailed(_) => RefusalDisposition::MediaOrIntegrityFault,
        }
    }
}

impl Display for FrameCacheDenial {
    fn fmt(&self, f: &mut Formatter<'_>) -> fmt::Result {
        match self {
            Self::Closed => f.write_str("the frame cache is closed"),
            Self::GenerationMismatch { current, requested } => {
                write!(f, "requested frame generation {requested:?}, current generation {current:?}")
            }
            Self::ExceedsShardCapacity { capacity_bytes, requested_bytes } => {
                write!(f, "{requested_bytes} frame bytes exceed the {capacity_bytes}-byte shard")
            }
            Self::CapacityPinned { capacity_bytes, pinned_bytes, requested_bytes } => write!(
                f, "{requested_bytes} frame bytes cannot fit in a {capacity_bytes}-byte shard with {pinned_bytes} bytes pinned"
            ),
            Self::CapacityReserved { capacity_bytes, reserved_bytes, requested_bytes } => write!(
                f, "{requested_bytes} frame bytes cannot fit in a {capacity_bytes}-byte shard with {reserved_bytes} bytes reserved for loads"
            ),
            Self::LoadInProgress => f.write_str("a load for the frame is already in progress"),
            Self::InvalidatedDuringLoad => f.write_str("the frame was invalidated during its load"),
            Self::AllocationFailed(_) => f.write_str("frame buffer allocation failed"),
            Self::LoadFailed(_) => f.write_str("frame load failed"),
        }
    }
}

impl Error for FrameCacheDenial {
    fn source(&self) -> Option<&(dyn Error + 'static)> {
        match self {
            Self::AllocationFailed(error) => Some(error),
            Self::LoadFailed(error) => Some(error),
            _ => None,
        }
    }
}
