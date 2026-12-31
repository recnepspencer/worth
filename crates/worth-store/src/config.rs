//! How a store is opened.

mod replica;
pub(crate) use replica::EXTENSION_HEAD;
pub use replica::{ReplicaConfig, DEFAULT_REPLICA_CHECKPOINT_EVERY_RECORDS, REPLICA_PART_BYTES};

use worth_id::HomeId;

use crate::blob::BlobSettings;
use crate::{BatchingPolicy, Error, SharedCachePool, StorageBudgetEnvelope, TailFence};

/// The default admission ceiling of one logical commit: 256 MiB.
pub const DEFAULT_MAX_COMMIT_BYTES: u64 = 256 << 20;
/// The longest logical commit the WAL protocol carries: 1 GiB. Recovery,
/// voters, replicas and archives accept records up to it whatever the
/// admission ceiling of the node reading them.
pub const MAX_PROTOCOL_COMMIT_BYTES: u64 = crate::kernel::MAX_PROTOCOL_COMMIT_BYTES;
/// The longest record one WAL frame carries: longer records are chunked.
const MAX_FRAME_PAYLOAD: u64 = 16 << 20;

const DEFAULT_SEGMENT_BYTES: u64 = 64 << 20;
const MIN_SEGMENT_BYTES: u64 = 4096;
const DEFAULT_BLOB_BATCH_BYTES: usize = 4 << 20;
const MIN_BLOB_BATCH_BYTES: usize = 64 << 10;
const DEFAULT_BLOB_SEGMENT_BYTES: u64 = 64 << 20;
const MIN_BLOB_SEGMENT_BYTES: u64 = 128 << 10;
const DEFAULT_BLOB_COMPACT_DEAD_PERCENT: u8 = 50;
#[derive(Clone)]
pub enum StorageCache {
    Private(StorageBudgetEnvelope),
    Shared(SharedCachePool),
}

/// Complete operator settings independent of the media identity.
/// A shared pool brings its own envelope, so two cache budgets cannot conflict.
// v2-guard: plain-data
#[derive(Clone)]
pub struct StoragePolicy {
    pub cache: StorageCache,
    pub segment_bytes: u64,
    pub batching: BatchingPolicy,
    pub lease_ttl_epochs: u32,
    pub blob_batch_bytes: usize,
    pub blob_segment_bytes: u64,
    pub blob_compaction_dead_percent: u8,
    pub max_commit_bytes: u64,
    pub tail_fence: TailFence,
    pub replica: ReplicaConfig,
}

impl Default for StoragePolicy {
    fn default() -> Self {
        Self {
            cache: StorageCache::Private(StorageBudgetEnvelope::default()),
            segment_bytes: DEFAULT_SEGMENT_BYTES,
            batching: BatchingPolicy::default(),
            lease_ttl_epochs: 2,
            blob_batch_bytes: DEFAULT_BLOB_BATCH_BYTES,
            blob_segment_bytes: DEFAULT_BLOB_SEGMENT_BYTES,
            blob_compaction_dead_percent: DEFAULT_BLOB_COMPACT_DEAD_PERCENT,
            max_commit_bytes: DEFAULT_MAX_COMMIT_BYTES,
            tail_fence: TailFence::ManifestPinned,
            replica: ReplicaConfig::default(),
        }
    }
}

/// The settings of one store.
///
/// `home` names the store: the manifest and every WAL segment carry it, and
/// opening media written for another home is refused. Stores that share a
/// [`SharedCachePool`] share its frames and its budget envelope.
#[derive(Clone)]
pub struct StoreConfig {
    pub(crate) birth_source:
        Option<std::sync::Arc<dyn Fn() -> Result<crate::BirthKey, Error> + Send + Sync>>,
    pub(crate) home: HomeId,
    cache: StorageCache,
    pub(crate) segment_bytes: u64,
    pub(crate) batching: BatchingPolicy,
    pub(crate) lease_ttl_epochs: u32,
    pub(crate) blob: BlobSettings,
    pub(crate) max_commit_bytes: u64,
    pub(crate) tail_fence: TailFence,
    pub(crate) replica: ReplicaConfig,
}

impl StoreConfig {
    /// The defaults: a private cache pool under the default envelope, 64 MiB
    /// WAL segments, the default group-commit policy, staging leases reaped
    /// after two further recovery epochs, 4 MiB blob upload batches, and
    /// 64 MiB blob segments compacted once more than half dead, and a
    /// [`DEFAULT_MAX_COMMIT_BYTES`] commit ceiling.
    pub fn new(home: HomeId) -> Self {
        Self::configured(home, StoragePolicy::default())
    }

    pub fn configured(home: HomeId, policy: StoragePolicy) -> Self {
        let StoragePolicy {
            cache,
            segment_bytes,
            batching,
            lease_ttl_epochs,
            blob_batch_bytes,
            blob_segment_bytes,
            blob_compaction_dead_percent,
            max_commit_bytes,
            tail_fence,
            replica,
        } = policy;
        Self {
            home,
            birth_source: None,
            cache,
            segment_bytes,
            batching,
            lease_ttl_epochs,
            blob: BlobSettings {
                batch_bytes: blob_batch_bytes,
                segment_bytes: blob_segment_bytes,
                compact_dead_percent: blob_compaction_dead_percent,
            },
            max_commit_bytes,
            tail_fence,
            replica,
        }
    }

    /// Replace the storage policy while retaining the home identity and any
    /// configured birth key source.
    #[must_use]
    pub fn with_policy(self, policy: StoragePolicy) -> Self {
        Self {
            birth_source: self.birth_source,
            ..Self::configured(self.home, policy)
        }
    }

    /// Supply a key only when admitting a writer without one. Existing
    /// manifest keys always take precedence, including on clean reopen.
    #[must_use]
    pub fn with_birth_source(
        mut self,
        source: impl Fn() -> Result<crate::BirthKey, Error> + Send + Sync + 'static,
    ) -> Self {
        self.birth_source = Some(std::sync::Arc::new(source));
        self
    }

    /// Select a private pool and WAL budget, replacing any shared pool.
    pub fn with_envelope(mut self, envelope: StorageBudgetEnvelope) -> Self {
        self.cache = StorageCache::Private(envelope);
        self
    }

    /// Shares `pool` (and its envelope) with other stores. Each store open
    /// on one pool must have a distinct `HomeId`: see [`SharedCachePool`].
    pub fn with_cache_pool(mut self, pool: SharedCachePool) -> Self {
        self.cache = StorageCache::Shared(pool);
        self
    }

    /// Rolls to a new WAL segment once one reaches `bytes` (at least 4 KiB).
    pub fn with_segment_bytes(mut self, bytes: u64) -> Self {
        self.segment_bytes = bytes;
        self
    }

    pub fn with_batching(mut self, policy: BatchingPolicy) -> Self {
        self.batching = policy;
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

    /// Admission ceiling for logical WAL commits (default
    /// [`DEFAULT_MAX_COMMIT_BYTES`]; from 16 MiB up to
    /// [`MAX_PROTOCOL_COMMIT_BYTES`]). Admission only: a longer commit is
    /// refused with [`Error::TooLarge`] before anything is written, while
    /// recovery, voters, replicas and archives still read every record the
    /// protocol carries, so lowering it never strands a written log.
    pub fn with_max_commit_bytes(mut self, bytes: u64) -> Self {
        self.max_commit_bytes = bytes;
        self
    }

    pub fn max_commit_bytes(&self) -> u64 {
        self.max_commit_bytes
    }

    /// How strict receipts fence the WAL tail (default [`TailFence::ManifestPinned`]).
    pub fn with_tail_fence(mut self, fence: TailFence) -> Self {
        self.tail_fence = fence;
        self
    }

    pub fn tail_fence(&self) -> TailFence {
        self.tail_fence
    }

    /// Configures replica checkpoint cadence and WAL retirement.
    pub fn with_replica(mut self, replica: ReplicaConfig) -> Self {
        self.replica = replica;
        self
    }

    pub fn replica(&self) -> ReplicaConfig {
        self.replica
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
        if !(MAX_FRAME_PAYLOAD..=MAX_PROTOCOL_COMMIT_BYTES).contains(&self.max_commit_bytes) {
            return Err(Error::InvalidConfig {
                reason: "the commit ceiling must lie between 16 MiB and 1 GiB",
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
        match &self.cache {
            StorageCache::Private(envelope) => SharedCachePool::new(*envelope),
            StorageCache::Shared(pool) => pool.clone(),
        }
    }

    /// Same-Home snapshots and replicas must never alias writer frames.
    pub(crate) fn isolate_cache(&mut self) {
        if let StorageCache::Shared(pool) = &self.cache {
            self.cache = StorageCache::Private(pool.envelope());
        }
    }
}
