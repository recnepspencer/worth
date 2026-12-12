//! How a store is opened.

use worth_id::HomeId;

use crate::blob::BlobSettings;
use crate::{Error, SharedCachePool, StorageBudgetEnvelope, WalGroupCommitPolicy};

const DEFAULT_SEGMENT_BYTES: u64 = 64 << 20;
const MIN_SEGMENT_BYTES: u64 = 4096;
const DEFAULT_BLOB_BATCH_BYTES: usize = 4 << 20;
const MIN_BLOB_BATCH_BYTES: usize = 64 << 10;
const DEFAULT_BLOB_SEGMENT_BYTES: u64 = 64 << 20;
const MIN_BLOB_SEGMENT_BYTES: u64 = 128 << 10;
const DEFAULT_BLOB_COMPACT_DEAD_PERCENT: u8 = 50;

/// The settings of one store.
///
/// `home` names the store: the manifest and every WAL segment carry it, and
/// opening media written for another home is refused. Stores that share a
/// [`SharedCachePool`] share its frames and its budget envelope.
#[derive(Clone)]
pub struct StoreConfig {
    pub(crate) home: HomeId,
    pub(crate) pool: Option<SharedCachePool>,
    pub(crate) envelope: StorageBudgetEnvelope,
    pub(crate) segment_bytes: u64,
    pub(crate) group_commit: WalGroupCommitPolicy,
    pub(crate) lease_ttl_epochs: u32,
    pub(crate) blob: BlobSettings,
    pub(crate) voter_wall: std::sync::Arc<dyn Fn() -> Option<u64> + Send + Sync>,
}

impl StoreConfig {
    /// Local Unix microseconds for voter clock admission. The default
    /// logical origin supports stores without a real-time authority.
    #[must_use]
    pub fn with_voter_clock(
        mut self,
        wall: impl Fn() -> Option<u64> + Send + Sync + 'static,
    ) -> Self {
        self.voter_wall = std::sync::Arc::new(wall);
        self
    }

    /// The defaults: a private cache pool under the default envelope, 64 MiB
    /// WAL segments, the default group-commit policy, staging leases reaped
    /// after two further recovery epochs, 4 MiB blob upload batches, and
    /// 64 MiB blob segments compacted once more than half dead.
    pub fn new(home: HomeId) -> Self {
        Self {
            home,
            pool: None,
            envelope: StorageBudgetEnvelope::default(),
            segment_bytes: DEFAULT_SEGMENT_BYTES,
            group_commit: WalGroupCommitPolicy::default(),
            lease_ttl_epochs: 2,
            voter_wall: std::sync::Arc::new(|| Some(0)),
            blob: BlobSettings {
                batch_bytes: DEFAULT_BLOB_BATCH_BYTES,
                segment_bytes: DEFAULT_BLOB_SEGMENT_BYTES,
                compact_dead_percent: DEFAULT_BLOB_COMPACT_DEAD_PERCENT,
            },
        }
    }

    /// Bounds a private cache pool and the WAL tail by `envelope`.
    pub fn with_envelope(mut self, envelope: StorageBudgetEnvelope) -> Self {
        self.envelope = envelope;
        self
    }

    /// Shares `pool` (and its envelope) with other stores. Each store open
    /// on one pool must have a distinct `HomeId`: see [`SharedCachePool`].
    pub fn with_cache_pool(mut self, pool: SharedCachePool) -> Self {
        self.envelope = pool.envelope();
        self.pool = Some(pool);
        self
    }

    /// Rolls to a new WAL segment once one reaches `bytes` (at least 4 KiB).
    pub fn with_segment_bytes(mut self, bytes: u64) -> Self {
        self.segment_bytes = bytes;
        self
    }

    pub fn with_group_commit(mut self, policy: WalGroupCommitPolicy) -> Self {
        self.group_commit = policy;
        self
    }

    /// Reaps a staging lease once `epochs` recoveries passed since it began.
    pub fn with_lease_ttl_epochs(mut self, epochs: u32) -> Self {
        self.lease_ttl_epochs = epochs;
        self
    }

    /// Flushes a blob upload durably once `bytes` of whole chunks gathered
    /// (at least one 64 KiB chunk): one segment sync and one lease-log sync
    /// per batch, so a crash loses at most the batch in flight.
    pub fn with_blob_batch_bytes(mut self, bytes: usize) -> Self {
        self.blob.batch_bytes = bytes;
        self
    }

    /// Rolls blob appends to a fresh segment file once one reaches `bytes`
    /// (at least 128 KiB). Only sealed segments are unlinked or compacted.
    pub fn with_blob_segment_bytes(mut self, bytes: u64) -> Self {
        self.blob.segment_bytes = bytes;
        self
    }

    /// Compacts a sealed blob segment once more than `percent` of its bytes
    /// are dead (at most 100, which never compacts).
    pub fn with_blob_compaction_dead_percent(mut self, percent: u8) -> Self {
        self.blob.compact_dead_percent = percent;
        self
    }

    pub fn home(&self) -> HomeId {
        self.home
    }

    pub(crate) fn validate(&self) -> Result<(), Error> {
        if self.segment_bytes < MIN_SEGMENT_BYTES {
            return Err(Error::InvalidConfig {
                reason: "WAL segments must be at least 4 KiB",
            });
        }
        if self.blob.batch_bytes < MIN_BLOB_BATCH_BYTES {
            return Err(Error::InvalidConfig {
                reason: "blob batches must hold at least one 64 KiB chunk",
            });
        }
        if self.blob.segment_bytes < MIN_BLOB_SEGMENT_BYTES {
            return Err(Error::InvalidConfig {
                reason: "blob segments must be at least 128 KiB",
            });
        }
        if self.blob.compact_dead_percent > 100 {
            return Err(Error::InvalidConfig {
                reason: "a compaction threshold is a percentage",
            });
        }
        Ok(())
    }

    pub(crate) fn cache_pool(&self) -> SharedCachePool {
        self.pool
            .clone()
            .unwrap_or_else(|| SharedCachePool::new(self.envelope))
    }
}
