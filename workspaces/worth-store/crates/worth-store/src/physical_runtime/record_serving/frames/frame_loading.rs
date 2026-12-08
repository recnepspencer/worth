mod cache_read;
pub(in crate::physical_runtime) mod cached_frame;
mod loaded_frame;
mod loading;
mod read_source;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(in crate::physical_runtime::record_serving) enum ExactFrameSourceExtent {
    #[cfg(feature = "certification-test-authority")]
    CoordinateOnly,
    CompleteArtifact(std::num::NonZeroU64),
    /// A published route bounds the frame; an arena may grow independently.
    ArenaRange(worth_store_physical_format::ExtentArenaRange),
}

pub(in crate::physical_runtime::record_serving) use super::frame_load_failure::{
    FrameLoadFailure, FrameLoadFailureKind,
};
pub(in crate::physical_runtime::record_serving) use loaded_frame::LoadedPhysicalFrame;
pub(in crate::physical_runtime::record_serving) use read_source::CanonicalFrameReadSource;
pub(in crate::physical_runtime::record_serving::frames) use read_source::DirectFrameReadSource;
