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
    pub fn rotate_archive(
        &self,
        dst: &mut super::BackupArchive,
        request: crate::BackupRequest,
    ) -> Result<(crate::RangeReceipt, crate::BackupReceipt), Error> {
        let release = super::backup::release(&self.core.program, request.deployment);
        Ok(self.core.rel.rotate_archive(&mut dst.0, request, release)?)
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
    pub fn verify_archive(
        &self,
        dst: &super::BackupArchive,
        limits: crate::RecoveryLimits,
    ) -> Result<crate::ArchiveStatus, Error> {
        Ok(self.core.rel.store().verify_archive(&dst.0, limits)?)
    }
    pub fn archive_checkpoint(&self, dst: &mut super::BackupArchive) -> Result<u64, Error> {
        Ok(self.core.rel.archive_checkpoint(&mut dst.0)?)
    }
    pub fn archive_reclaim(
        &self,
        dst: &mut super::BackupArchive,
        limits: ReclaimLimits,
    ) -> Result<ReclaimReport, Error> {
        Ok(self
            .core
            .rel
            .reclaim_with_archive(limits, Some(&mut dst.0))?)
    }
    /// Attest independent signature verification and durable terminal custody.
    pub fn confirm_witness(
        &self,
        request: &crate::AnchorRequest,
        retained: [u8; 32],
    ) -> Result<crate::ArchiveStatus, Error> {
        Ok(self.core.rel.store().confirm_witness(request, retained)?)
    }

    /// Without a report, only compute the removal plan. Applying a plan
    /// rechecks current custody, dependencies and pins under exclusive borrow.
    pub fn prune_archive(
        &self,
        dst: &mut super::BackupArchive,
        old: crate::RangeReceipt,
        limits: crate::RecoveryLimits,
        apply: Option<crate::PruneReport>,
    ) -> Result<crate::PruneReport, Error> {
        Ok(dst.0.prune(self.core.rel.store(), old, limits, apply)?)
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

impl<P> super::Home<P> {
    /// Seal admission, archive closing discards and checkpoint the exact tip.
    pub fn close_with_archive(&self, dst: &mut super::BackupArchive) -> Result<(), Error> {
        self.core
            .rel
            .close_with_archive(Some(&mut dst.0), super::branch_records::forget_discarded)
    }
}
