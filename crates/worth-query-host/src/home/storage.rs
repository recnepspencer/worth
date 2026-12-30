//! The home's storage handle: what the page cache holds, the budget it
//! fills lazily up to, blob reclamation within limits, incremental blob
//! scrubbing, and the bounded retirement of keyed-run receipts and durable
//! memo rows.

use std::time::Duration;

use worth_relational::MemoSweepLimits;
use worth_store::{CacheStats, ReclaimLimits, ReclaimReport, ScrubReport, StorageBudgetEnvelope};

use super::Core;
use crate::Error;

/// What one step of [`HomeStorage::retire_memos_within_budget`] did.
// v2-guard: plain-data
#[derive(Clone, Copy, Debug, Default, Eq, PartialEq)]
pub struct MemoRetirement {
    pub rows_examined: usize,
    pub rows_retired: usize,
    /// The pass has rows yet to examine, or ended with the home still over
    /// its budget: another step resumes it or starts the next.
    pub more_remaining: bool,
}

/// What one step of [`HomeStorage::retire_expired_records`] did.
// v2-guard: plain-data
#[derive(Clone, Copy, Debug, Default, Eq, PartialEq)]
pub struct ExpiredRecordRetirement {
    pub rows_retired: usize,
    pub more_remaining: bool,
}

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
        Ok(worth_store::Store::activate_archive(
            self.core.rel.archive_control(),
            receipt,
        )?)
    }
    pub fn archive_status(&self) -> Result<Option<worth_store::ArchiveStatus>, Error> {
        Ok(worth_store::Store::archive_status(
            self.core.rel.archive_control(),
        )?)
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
        self.core.require_open()?;
        // A fraction of a microsecond widens the age: a receipt is kept
        // a little longer, never retired early.
        let cutoff = self.core.now()?.saturating_sub_duration(older_than);
        Ok(self.core.rel.retire_keyed_runs(cutoff)?)
    }

    /// Retires durable memo rows no reading can use again: those another
    /// version of the program or of a producer wrote, and those computed on
    /// a branch since deleted or at a commit its history no longer holds,
    /// once `limits` suffice to prove it. While the home holds more rows than
    /// [`MemoBudget::max_durable_rows`](crate::MemoBudget::max_durable_rows)
    /// it also retires the excess, the oldest saved first among the rows of
    /// a step. Each step resumes where the last one stopped; calling until
    /// [`more_remaining`](MemoRetirement::more_remaining) is false reaches the
    /// budget. Steps may run at once.
    ///
    /// Only memo rows go, and a retired reading recomputes when it is next
    /// asked for. Blobs only their outputs held are
    /// [reclaimed](Self::reclaim_within_budget) like any other.
    pub fn retire_memos_within_budget(
        &self,
        limits: MemoSweepLimits,
    ) -> Result<MemoRetirement, Error> {
        self.core.require_open()?;
        // Read before the step reads its rows, so it never vouches for one
        // it could not have seen.
        let shown = self.core.rel.shown_end()?;
        let (from, retained) = {
            let memo = self.core.memo.lock()?;
            (memo.swept(), memo.budget().max_durable_rows())
        };
        let standing = crate::memo::stored::standing_under(
            &self.core.program,
            self.core.config.query.default_page_size,
        );
        let (retired, sweep) =
            (self.core.rel).retire_memos(from.last, limits, retained, standing)?;
        let within = retired.excess == 0;
        let mut memo = self.core.memo.lock()?;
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

    /// Sweeps up to `limit` expired keyed home records whose expiry timestamp
    /// is at or before the home's clock.
    pub fn retire_expired_records(&self, limit: usize) -> Result<ExpiredRecordRetirement, Error> {
        self.core.require_open()?;
        let (rows_retired, more_remaining) = self.core.rel.retire_expired_records(limit)?;
        Ok(ExpiredRecordRetirement {
            rows_retired,
            more_remaining,
        })
    }

    /// One turn of the home's own storage maintenance. A memo row that
    /// cannot be read does not hold up the blobs. Each part runs only when
    /// something moved or expired since it last finished, so an idle home's
    /// turn reads no media and publishes no checkpoint.
    pub(super) fn maintain(&self) -> Result<bool, Error> {
        let policy = self.core.config.engine.maintenance_policy();
        let end = self.core.rel.last_lsn().get();
        let memos = if self.core.memo.lock()?.swept().owed(end) {
            self.retire_memos_within_budget(policy.memos)
                .map(|step| step.more_remaining)
        } else {
            Ok(false)
        };
        let expiries = if self
            .core
            .rel
            .next_record_expiry()?
            .is_some_and(|at| at <= self.core.now().unwrap_or(worth_value::Timestamp::MIN))
        {
            self.retire_expired_records(policy.expired_records.get())
                .map(|step| step.more_remaining)
        } else {
            Ok(false)
        };
        let blobs = if self.core.rel.blob_reclaim_due()? {
            // Count only this pass. Foreground commits can advance the
            // log while the collector is blocked by an oversized artifact.
            let worth_home::BlobReclamation {
                report,
                uploads_retired,
            } = self.core.rel.reclaim_blobs(policy.blobs)?;
            report.more_remaining
                && (report.objects_removed != 0
                    || report.chunks_removed != 0
                    || uploads_retired != 0)
        } else {
            false
        };
        Ok(memos? | expiries? | blobs)
    }

    /// Logical blob object lookups since open, including maintenance.
    pub fn blob_reads(&self) -> u64 {
        self.core.rel.blobs().object_reads()
    }

    /// Frames, bytes, hits, misses and evictions of the page cache.
    pub fn cache_stats(&self) -> CacheStats {
        self.core.rel.cache_pool().stats()
    }

    /// The ceilings the page cache fills lazily up to.
    pub fn storage_budget(&self) -> StorageBudgetEnvelope {
        self.core.rel.cache_pool().envelope()
    }

    /// Explicit maintenance pass: runs full reachability reclamation over the
    /// page table, compacting the CoW index arena and truncating `pages/slots.dat`.
    /// Answers kept from previews are let go first, with the pages they pin.
    pub fn reclaim_pages(&self) -> Result<usize, Error> {
        self.core.memo.lock()?.forget_previews();
        Ok(self.core.rel.reclaim_pages()?)
    }

    /// Collects objects outside retained history, snapshots, home records,
    /// staging and active readers. Limits apply to object and chunk deletion.
    pub fn reclaim_within_budget(&self, limits: ReclaimLimits) -> Result<ReclaimReport, Error> {
        Ok(self.core.rel.reclaim_blobs(limits)?.report)
    }

    /// Verifies up to `max_chunks` blob chunks, resuming where the last
    /// step stopped.
    pub fn scrub_step(&self, max_chunks: usize) -> Result<ScrubReport, Error> {
        Ok(self.core.rel.blobs().scrub_step(max_chunks)?)
    }
}
