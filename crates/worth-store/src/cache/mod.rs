//! The sharded frame cache and the budget envelope it lives in.

mod budget;
mod pool;
mod shard;

pub use budget::{StorageBudgetEnvelope, StorageRequest, StorageUsage};
pub use pool::{CacheStats, SharedCachePool, CACHE_SHARDS};

pub(crate) use shard::{identity, FrameKey};

/// The bytes one frame's page slot occupies on the media: the unit the
/// envelope's per-shard floor is counted in.
pub(crate) const PAGE_SLOT_BYTES: usize = 4096;
