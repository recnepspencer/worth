//! The home's storage handle: what the page cache holds, the budget it
//! fills lazily up to, blob reclamation within limits, and incremental
//! blob scrubbing, and the bounded retirement of keyed-run receipts.

use std::time::Duration;

use worth_store::{CacheStats, ReclaimLimits, ReclaimReport, ScrubReport, StorageBudgetEnvelope};
use worth_value::Timestamp;

use super::Core;
use crate::lifecycle::FrontDoorOp;
use crate::Error;

/// Storage maintenance of one home.
pub struct HomeStorage<'h> {
    core: &'h Core,
}

impl<'h> HomeStorage<'h> {
    pub fn backup(
        &self,
        dst: &mut super::BackupArchive,
        request: worth_store::BackupRequest,
    ) -> Result<worth_store::BackupReceipt, Error> {
        let release = super::backup::release(&self.core.program, request.deployment);
        Ok(self.core.rel.backup(&mut dst.0, request, release)?)
    }

    pub fn start_archive(
        &self,
        dst: &mut super::BackupArchive,
        plan: worth_store::ArchivePlan,
    ) -> Result<worth_store::BackupReceipt, Error> {
        let release = super::backup::release(&self.core.program, plan.request.deployment);
        Ok(self.core.rel.start_archive(&mut dst.0, plan, release)?)
    }
    pub fn activate_archive(
        &self,
        receipt: &worth_store::BackupReceipt,
    ) -> Result<worth_store::ArchiveStatus, Error> {
        Ok(self.core.rel.store().activate_archive(receipt)?)
    }
    pub fn archive_status(&self) -> Result<Option<worth_store::ArchiveStatus>, Error> {
        Ok(self.core.rel.store().archive_status()?)
    }
    pub fn archive_step(
        &self,
        dst: &mut super::BackupArchive,
        limit: u64,
    ) -> Result<worth_store::ArchiveStatus, Error> {
        Ok(self.core.rel.archive_step(&mut dst.0, limit)?)
    }
    pub fn end_archive(
        &self,
        expected: worth_store::ArchiveId,
        mode: worth_store::ArchiveEnd,
    ) -> Result<worth_store::ArchiveStatus, Error> {
        Ok(self.core.rel.end_archive(expected, mode)?)
    }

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

    /// Periodic maintenance can skip a checkpoint when no object or
    /// upload exists and replay is still short.
    pub fn maintain(&self, limits: ReclaimLimits) -> Result<ReclaimReport, Error> {
        let store = self.core.rel.store();
        if !store.blobs().has_artifacts()
            && store
                .last_lsn()
                .get()
                .saturating_sub(store.checkpoint_reader()?.checkpoint_lsn())
                < 4096
        {
            return Ok(ReclaimReport::default());
        }
        self.reclaim_within_budget(limits)
    }

    /// Collects objects outside retained history, snapshots, home records,
    /// staging and active readers. Limits apply to object and chunk deletion.
    pub fn reclaim_within_budget(&self, limits: ReclaimLimits) -> Result<ReclaimReport, Error> {
        Ok(self.core.rel.reclaim_blobs(limits)?)
    }

    /// Verifies up to `max_chunks` blob chunks, resuming where the last
    /// step stopped.
    pub fn scrub_step(&self, max_chunks: usize) -> Result<ScrubReport, Error> {
        Ok(self.core.rel.store().blobs().scrub_step(max_chunks)?)
    }
}
