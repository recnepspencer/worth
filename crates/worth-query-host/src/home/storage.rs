//! The home's storage handle: what the page cache holds, the budget it
//! fills lazily up to, blob reclamation within limits, and incremental
//! blob scrubbing, and the bounded retirement of keyed-run receipts.

use std::time::Duration;

use worth_store::{CacheStats, ReclaimLimits, ReclaimReport, ScrubReport, StorageBudgetEnvelope};
use worth_value::{BlobRef, Timestamp};

use super::Core;
use crate::lifecycle::FrontDoorOp;
use crate::Error;

/// Storage maintenance of one home.
pub struct HomeStorage<'h> {
    core: &'h Core,
}

impl<'h> HomeStorage<'h> {
    pub(super) fn new(core: &'h Core) -> Self {
        Self { core }
    }

    /// Retires every keyed-run receipt older than `older_than` by the
    /// home's clock, so a replay of one of those keys runs afresh; answers
    /// how many were retired. The retention watermark never falls.
    pub fn retire_keyed_runs(&self, older_than: Duration) -> Result<usize, Error> {
        self.core.admit(FrontDoorOp::RetireKeyedRuns)?;
        let now = self.core.now()?.unix_micros();
        let age = i64::try_from(older_than.as_micros()).unwrap_or(i64::MAX);
        let cutoff = Timestamp::from_unix_micros(now.saturating_sub(age));
        Ok(self.core.rel.retire_keyed_runs(cutoff)?)
    }

    /// Frames, bytes, hits, misses and evictions of the page cache.
    pub fn cache_stats(&self) -> CacheStats {
        self.core.rel.store().pages().cache_pool().stats()
    }

    /// The ceilings the page cache fills lazily up to.
    pub fn storage_budget(&self) -> StorageBudgetEnvelope {
        self.core.rel.store().pages().cache_pool().envelope()
    }

    /// Deletes blobs outside `live` and chunks nothing references, within
    /// `limits`. A blob committed since the last checkpoint, or named by an
    /// open or resumable upload, is never collected.
    pub fn reclaim_within_budget(
        &self,
        live: &[BlobRef],
        limits: ReclaimLimits,
    ) -> Result<ReclaimReport, Error> {
        let live: Vec<_> = live
            .iter()
            .map(|blob| worth_store::BlobId::from_bytes(blob.chunk_root()))
            .collect();
        Ok(self
            .core
            .rel
            .store()
            .blobs()
            .reclaim_within_budget(&live, limits)?)
    }

    /// Verifies up to `max_chunks` blob chunks, resuming where the last
    /// step stopped.
    pub fn scrub_step(&self, max_chunks: usize) -> Result<ScrubReport, Error> {
        Ok(self.core.rel.store().blobs().scrub_step(max_chunks)?)
    }
}
