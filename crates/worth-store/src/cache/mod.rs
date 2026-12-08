//! The sharded frame cache and the budget envelope it lives in.

mod budget;
mod pool;
mod shard;

pub use budget::{StorageBudgetEnvelope, StorageRequest, StorageUsage};
pub use pool::{CacheStats, SharedCachePool, CACHE_SHARDS};

pub(crate) use shard::{identity, FrameKey};
