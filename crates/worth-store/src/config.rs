//! How a store is opened.

use worth_id::HomeId;

use crate::{Error, SharedCachePool, StorageBudgetEnvelope, WalGroupCommitPolicy};

const DEFAULT_SEGMENT_BYTES: u64 = 64 << 20;
const MIN_SEGMENT_BYTES: u64 = 4096;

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
}

impl StoreConfig {
    /// The defaults: a private cache pool under the default envelope, 64 MiB
    /// WAL segments, the default group-commit policy, and staging leases
    /// reaped after two further recovery epochs.
    pub fn new(home: HomeId) -> Self {
        Self {
            home,
            pool: None,
            envelope: StorageBudgetEnvelope::default(),
            segment_bytes: DEFAULT_SEGMENT_BYTES,
            group_commit: WalGroupCommitPolicy::default(),
            lease_ttl_epochs: 2,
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

    pub fn home(&self) -> HomeId {
        self.home
    }

    pub(crate) fn validate(&self) -> Result<(), Error> {
        if self.segment_bytes < MIN_SEGMENT_BYTES {
            return Err(Error::InvalidConfig {
                reason: "WAL segments must be at least 4 KiB",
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
