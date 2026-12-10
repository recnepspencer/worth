//! The four-inequality storage budget.

use worth_id::usize_to_u64;

use crate::cache::pool::CACHE_SHARDS;
use crate::cache::PAGE_SLOT_BYTES;
use crate::{BudgetResource, Error};

/// The memory a store (or a pool of stores) may hold, as four inequalities
/// every admission keeps true:
///
/// 1. resident frame bytes `<=` `cache_bytes` (enforced per shard, each
///    shard holding at most `cache_bytes / 16`),
/// 2. pinned frame bytes `<=` `pinned_bytes`,
/// 3. dirty page bytes of one home `<=` `dirty_bytes`,
/// 4. unflushed WAL tail bytes `<=` `wal_tail_bytes`.
///
/// A valid envelope leaves room for clean, evictable frames:
/// `pinned_bytes + dirty_bytes <= cache_bytes`, and every shard fits a page.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct StorageBudgetEnvelope {
    cache_bytes: u64,
    pinned_bytes: u64,
    dirty_bytes: u64,
    wal_tail_bytes: u64,
}

/// Bytes currently held against an envelope.
// v2-guard: plain-data
#[derive(Clone, Copy, Debug, Default, Eq, PartialEq)]
pub struct StorageUsage {
    pub resident: u64,
    pub pinned: u64,
    pub dirty: u64,
    pub wal_tail: u64,
}

/// One admission request against an envelope.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum StorageRequest {
    Resident(u64),
    Pin(u64),
    Dirty(u64),
    WalTail(u64),
}

impl Default for StorageBudgetEnvelope {
    fn default() -> Self {
        Self {
            cache_bytes: 64 << 20,
            pinned_bytes: 16 << 20,
            dirty_bytes: 16 << 20,
            wal_tail_bytes: 4 << 20,
        }
    }
}

impl StorageBudgetEnvelope {
    pub fn new(
        cache_bytes: u64,
        pinned_bytes: u64,
        dirty_bytes: u64,
        wal_tail_bytes: u64,
    ) -> Result<Self, Error> {
        let shard_floor = usize_to_u64(CACHE_SHARDS * PAGE_SLOT_BYTES);
        if cache_bytes < shard_floor {
            return Err(Error::InvalidConfig {
                reason: "cache_bytes must hold one page per shard (64 KiB)",
            });
        }
        if pinned_bytes
            .checked_add(dirty_bytes)
            .is_none_or(|held| held > cache_bytes)
        {
            return Err(Error::InvalidConfig {
                reason: "pinned_bytes + dirty_bytes must not exceed cache_bytes",
            });
        }
        Ok(Self {
            cache_bytes,
            pinned_bytes,
            dirty_bytes,
            wal_tail_bytes,
        })
    }

    pub fn cache_bytes(&self) -> u64 {
        self.cache_bytes
    }

    pub fn pinned_bytes(&self) -> u64 {
        self.pinned_bytes
    }

    pub fn dirty_bytes(&self) -> u64 {
        self.dirty_bytes
    }

    pub fn wal_tail_bytes(&self) -> u64 {
        self.wal_tail_bytes
    }

    /// The resident ceiling of one cache shard.
    pub fn shard_bytes(&self) -> u64 {
        self.cache_bytes / usize_to_u64(CACHE_SHARDS)
    }

    /// The envelope one shard enforces: its slice of the resident bytes.
    pub(crate) fn for_shard(&self) -> Self {
        Self {
            cache_bytes: self.shard_bytes(),
            ..*self
        }
    }

    /// Whether `request` keeps its inequality true on top of `usage`.
    pub fn admits(&self, usage: &StorageUsage, request: StorageRequest) -> bool {
        let (held, more, limit) = self.terms(usage, request);
        held.checked_add(more).is_some_and(|total| total <= limit)
    }

    /// [`Self::admits`], refusing with the overrun budget.
    pub(crate) fn admit(&self, usage: &StorageUsage, request: StorageRequest) -> Result<(), Error> {
        if self.admits(usage, request) {
            return Ok(());
        }
        let (_, requested, limit) = self.terms(usage, request);
        let resource = match request {
            StorageRequest::Resident(_) => BudgetResource::Resident,
            StorageRequest::Pin(_) => BudgetResource::Pinned,
            StorageRequest::Dirty(_) => BudgetResource::Dirty,
            StorageRequest::WalTail(_) => BudgetResource::WalTail,
        };
        Err(Error::BudgetExceeded {
            resource,
            requested,
            limit,
        })
    }

    fn terms(&self, usage: &StorageUsage, request: StorageRequest) -> (u64, u64, u64) {
        match request {
            StorageRequest::Resident(bytes) => (usage.resident, bytes, self.cache_bytes),
            StorageRequest::Pin(bytes) => (usage.pinned, bytes, self.pinned_bytes),
            StorageRequest::Dirty(bytes) => (usage.dirty, bytes, self.dirty_bytes),
            StorageRequest::WalTail(bytes) => (usage.wal_tail, bytes, self.wal_tail_bytes),
        }
    }
}
