//! Storage maintenance, backups, archives, cache stats, reclamation,
//! scrubbing and bounded retirement on `OpsHome`.

use std::time::Duration;

use worth_query_decl::WorthProgram;
use worth_query_host::Error;
use worth_query_runtime::{backup_release, stored_standing_under, BackupArchive, Core, MemoStats};
use worth_relational::{HolderCensus, MemoSweepLimits};
use worth_store::{
    ArchiveEnd, ArchiveId, ArchivePlan, BackupReceipt, BackupRequest, CacheStats,
    MediaCounterSnapshot, ReclaimLimits, ReclaimReport, ScrubReport, StorageBudgetEnvelope,
};

use super::OpsHome;

/// What one step of [`OpsHome::retire_memos_within_budget`] did.
// v2-guard: plain-data
#[derive(Clone, Copy, Debug, Default, Eq, PartialEq)]
pub struct MemoRetirement {
    pub rows_examined: usize,
    pub rows_retired: usize,
    pub more_remaining: bool,
}

/// What one step of [`OpsHome::retire_expired_records`] did.
// v2-guard: plain-data
#[derive(Clone, Copy, Debug, Default, Eq, PartialEq)]
pub struct ExpiredRecordRetirement {
    pub rows_retired: usize,
    pub more_remaining: bool,
}

pub(crate) fn retire_memos_core(
    core: &Core,
    limits: MemoSweepLimits,
) -> Result<MemoRetirement, Error> {
    core.require_open()?;
    let shown = core.rel.shown_end()?;
    let (from, retained) = {
        let memo = core.memo.lock()?;
        (memo.swept(), memo.budget().max_durable_rows())
    };
    let standing = stored_standing_under(&core.program, core.query_policy().default_page_size);
    let (retired, sweep) = core
        .rel
        .retire_memos(from.last, limits, retained, standing)?;
    let within = retired.excess == 0;
    let mut memo = core.memo.lock()?;
    if retired.rows != 0 {
        memo.backing.retired();
    }
    let swept = memo.sweep_stopped((from, shown), sweep.next(), within);
    Ok(MemoRetirement {
        rows_examined: sweep.examined(),
        rows_retired: retired.rows,
        more_remaining: swept.last.is_some() || !within,
    })
}

pub(crate) fn retire_expired_records_core(
    core: &Core,
    limit: usize,
) -> Result<ExpiredRecordRetirement, Error> {
    core.require_open()?;
    let (rows_retired, more_remaining) = core.rel.retire_expired_records(limit)?;
    Ok(ExpiredRecordRetirement {
        rows_retired,
        more_remaining,
    })
}

pub(crate) fn maintain_core(core: &Core) -> Result<bool, Error> {
    let policy = core.engine_config().maintenance_policy();
    let end = core.rel.last_lsn().get();
    let memos = if core.memo.lock()?.swept().owed(end) {
        retire_memos_core(core, policy.memos).map(|step| step.more_remaining)
    } else {
        Ok(false)
    };
    let expiries = if core
        .rel
        .next_record_expiry()?
        .is_some_and(|at| at <= core.now().unwrap_or(worth_value::Timestamp::MIN))
    {
        retire_expired_records_core(core, policy.expired_records.get())
            .map(|step| step.more_remaining)
    } else {
        Ok(false)
    };
    let blobs = if core.rel.blob_reclaim_due()? {
        let worth_home::BlobReclamation {
            report,
            uploads_retired,
        } = core.rel.reclaim_blobs(policy.blobs)?;
        report.more_remaining
            && (report.objects_removed != 0 || report.chunks_removed != 0 || uploads_retired != 0)
    } else {
        false
    };
    Ok(memos? | expiries? | blobs)
}

impl<P: worth_query_decl::lowering::ProgramScope> OpsHome<'_, P> {
    /// What the tier-two memo holds and has reused since the home opened.
    #[inline]
    pub fn memo_stats(&self) -> Result<MemoStats, Error> {
        Ok(self.core().memo.lock()?.stats())
    }

    /// The live holders of this home, by role.
    #[inline]
    pub fn census(&self) -> Result<HolderCensus, Error> {
        Ok(self.core().rel.census()?)
    }

    /// The media's operation counters since the home opened.
    #[inline]
    pub fn media_counters(&self) -> MediaCounterSnapshot {
        self.core().rel.media_counters()
    }
}

impl<P: WorthProgram> OpsHome<'_, P> {
    pub fn backup(
        &self,
        dst: &mut BackupArchive,
        request: BackupRequest,
    ) -> Result<BackupReceipt, Error> {
        let release = backup_release(&self.core().program, request.deployment);
        Ok(self.core().rel.backup(
            worth_query_runtime::backup_archive_mut(dst),
            request,
            release,
        )?)
    }

    pub fn start_archive(
        &self,
        dst: &mut BackupArchive,
        plan: ArchivePlan,
    ) -> Result<BackupReceipt, Error> {
        let release = backup_release(&self.core().program, plan.request.deployment);
        Ok(self.core().rel.start_archive(
            worth_query_runtime::backup_archive_mut(dst),
            plan,
            release,
        )?)
    }

    pub fn activate_archive(
        &self,
        receipt: &BackupReceipt,
    ) -> Result<worth_store::ArchiveStatus, Error> {
        Ok(worth_store::Store::activate_archive(
            self.core().rel.archive_control(),
            receipt,
        )?)
    }

    pub fn archive_status(&self) -> Result<Option<worth_store::ArchiveStatus>, Error> {
        Ok(worth_store::Store::archive_status(
            self.core().rel.archive_control(),
        )?)
    }

    pub fn archive_step(
        &self,
        dst: &mut BackupArchive,
        limit: u64,
    ) -> Result<worth_store::ArchiveStatus, Error> {
        Ok(self
            .core()
            .rel
            .archive_step(worth_query_runtime::backup_archive_mut(dst), limit)?)
    }

    pub fn end_archive(
        &self,
        expected: ArchiveId,
        mode: ArchiveEnd,
    ) -> Result<worth_store::ArchiveStatus, Error> {
        Ok(self.core().rel.end_archive(expected, mode)?)
    }

    /// Writes a checkpoint, so a reopen replays only what follows it.
    #[inline]
    pub fn checkpoint(&self) -> Result<u64, Error> {
        Ok(self.core().rel.checkpoint()?)
    }

    /// Durably advances the on-disk `durable_tail` floor to the synced WAL tip.
    #[inline]
    pub fn fence_tail(&self) -> Result<u64, Error> {
        Ok(self.core().rel.fence_tail()?)
    }

    /// Stop selected producer measurements and discard their counters.
    #[inline]
    pub fn reset_producer_stats(&self) -> Result<(), Error> {
        self.core().reset_producer_stats()
    }

    /// Retires every keyed-run receipt older than `older_than` by the home's clock.
    pub fn retire_keyed_runs(&self, older_than: Duration) -> Result<usize, Error> {
        self.core().require_open()?;
        let cutoff = self.core().now()?.saturating_sub_duration(older_than);
        Ok(self.core().rel.retire_keyed_runs(cutoff)?)
    }

    /// Retires durable memo rows no reading can use again, and excess rows over budget.
    pub fn retire_memos_within_budget(
        &self,
        limits: MemoSweepLimits,
    ) -> Result<MemoRetirement, Error> {
        retire_memos_core(self.core(), limits)
    }

    /// Sweeps up to `limit` expired keyed home records.
    pub fn retire_expired_records(&self, limit: usize) -> Result<ExpiredRecordRetirement, Error> {
        retire_expired_records_core(self.core(), limit)
    }

    /// Logical blob object lookups since open, including maintenance.
    pub fn blob_reads(&self) -> u64 {
        self.core().rel.blobs().object_reads()
    }

    /// Frames, bytes, hits, misses and evictions of the page cache.
    pub fn cache_stats(&self) -> CacheStats {
        self.core().rel.cache_pool().stats()
    }

    /// The ceilings the page cache fills lazily up to.
    pub fn storage_budget(&self) -> StorageBudgetEnvelope {
        self.core().rel.cache_pool().envelope()
    }

    /// Explicit maintenance pass: runs full reachability reclamation over the page table.
    pub fn reclaim_pages(&self) -> Result<usize, Error> {
        self.core().memo.lock()?.forget_previews();
        Ok(self.core().rel.reclaim_pages()?)
    }

    /// Collects objects outside retained history, snapshots, home records, staging and active readers.
    pub fn reclaim_within_budget(&self, limits: ReclaimLimits) -> Result<ReclaimReport, Error> {
        Ok(self.core().rel.reclaim_blobs(limits)?.report)
    }

    /// Verifies up to `max_chunks` blob chunks, resuming where the last step stopped.
    pub fn scrub_step(&self, max_chunks: usize) -> Result<ScrubReport, Error> {
        Ok(self.core().rel.blobs().scrub_step(max_chunks)?)
    }
}
