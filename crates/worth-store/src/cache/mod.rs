//! The sharded cache of frames and decoded nodes, and the budget envelope it lives in.

mod budget;
mod decoded;
mod entry;
mod pool;
mod shard;

pub use budget::{StorageBudgetEnvelope, StorageRequest, StorageUsage};
pub use decoded::DecodedCache;
pub use pool::{CacheStats, SharedCachePool, CACHE_SHARDS};

pub(crate) use decoded::Evicted;
pub(crate) use entry::{identity, FrameKey, NewFrame};

/// The bytes one frame's page slot occupies on the media: the unit the
/// envelope's per-shard floor is counted in.
pub(crate) const PAGE_SLOT_BYTES: usize = 4096;
