//! What each offline store command found, as plain data with one JSON
//! and one text rendering each.

use worth_store::{CacheStats, StorageBudgetEnvelope};

use crate::json::{budget_json, Json};

/// What the store's own recovery found, without changing the directory.
// v2-guard: plain-data
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct RecoverySummary {
    pub home: String,
    /// The recovery epoch the last open reserved; commits on disk carry it.
    pub epoch: u32,
    /// The last valid WAL position: new commits would continue after it.
    pub recovery_cut: u64,
    pub checkpoint_lsn: u64,
    /// Committed records after the checkpoint that a reopen replays.
    pub records_after_checkpoint: usize,
    pub segments_scanned: usize,
    pub frames_scanned: usize,
    /// Bytes past the last valid frame that recovery would cut.
    pub truncated_tail_bytes: u64,
}

/// One named artifact and its size.
// v2-guard: plain-data
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct Artifact {
    pub name: String,
    pub bytes: u64,
}

/// `store inspect`: the manifest's recovery facts, WAL segments, pages,
/// blobs and storage budget.
// v2-guard: plain-data
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct StoreInspection {
    pub recovery: RecoverySummary,
    pub manifest_bytes: u64,
    pub wal_segments: Vec<Artifact>,
    pub page_roots: usize,
    /// Pages reachable from the checkpoint's roots.
    pub pages: usize,
    pub page_bytes: u64,
    pub blobs: BlobCensus,
    pub budget: StorageBudgetEnvelope,
    pub cache: CacheStats,
}

/// `store blobs`: committed blobs, staging leases, chunks and their dedup.
// v2-guard: plain-data
#[derive(Clone, Debug, Default, Eq, PartialEq)]
pub struct BlobCensus {
    /// Each committed blob: its id and its length.
    pub blobs: Vec<Artifact>,
    pub logical_bytes: u64,
    pub chunks: u64,
    pub chunk_bytes: u64,
    /// Logical bytes deduplication kept off the media.
    pub dedup_saved_bytes: u64,
    /// The segment files holding the chunks and object records, their
    /// bytes on the media, and how many of those collection freed but
    /// compaction has not reclaimed yet.
    pub segments: u64,
    pub segment_bytes: u64,
    pub dead_bytes: u64,
    /// Chunks no committed blob or staging lease references.
    pub orphan_chunks: u64,
    pub orphan_bytes: u64,
    pub staged_leases: Vec<u64>,
    /// Chunks an earlier scrub or read set aside as corrupt.
    pub quarantined: u64,
}

/// One verification check.
#[derive(Clone, Copy, Debug, Eq, Ord, PartialEq, PartialOrd)]
pub enum CheckStatus {
    Pass,
    /// Recoverable: a crash leaves it, recovery repairs it.
    Warn,
    /// Corruption: bytes that should verify do not.
    Fail,
}

/// One named check and what it found.
// v2-guard: plain-data
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct Check {
    pub name: &'static str,
    pub status: CheckStatus,
    pub detail: String,
    /// The pages, blobs or chunks that failed it.
    pub failures: Vec<String>,
}

/// `store verify`: manifest, WAL frames, page reachability and blob hashes.
// v2-guard: plain-data
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct VerifyReport {
    pub recovery: Option<RecoverySummary>,
    pub checks: Vec<Check>,
}

impl VerifyReport {
    /// Whether no check failed.
    pub fn passed(&self) -> bool {
        self.checks
            .iter()
            .all(|check| check.status != CheckStatus::Fail)
    }
}

/// `store recover --dry-run`: what a reopen's recovery would do.
// v2-guard: plain-data
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct RecoveryDryRun {
    pub recovery: RecoverySummary,
    /// The epoch a reopen would reserve: every open reserves a fresh one.
    pub next_epoch: u32,
    /// Whether every byte of the directory was the same afterwards.
    pub directory_untouched: bool,
}

/// One bounded scrub step.
// v2-guard: plain-data
#[derive(Clone, Debug, Default, Eq, PartialEq)]
pub struct ScrubStep {
    pub chunks_checked: u64,
    pub corrupt_chunks: Vec<String>,
}

/// `store scrub`: a full incremental pass over blob chunks and pages.
// v2-guard: plain-data
#[derive(Clone, Debug, Default, Eq, PartialEq)]
pub struct ScrubRun {
    pub max_chunks_per_step: usize,
    pub steps: Vec<ScrubStep>,
    pub pages_checked: usize,
    /// Every chunk whose bytes no longer hash to its name.
    pub corrupt_chunks: Vec<String>,
    /// Every reachable page that failed its checksum or could not be read.
    pub corrupt_pages: Vec<String>,
}

impl ScrubRun {
    /// Whether the pass found no bit rot.
    pub fn clean(&self) -> bool {
        self.corrupt_chunks.is_empty() && self.corrupt_pages.is_empty()
    }
}

fn strings(items: &[String]) -> Json {
    Json::arr(items, |item| Json::str(item.clone()))
}

fn artifacts(items: &[Artifact]) -> Json {
    Json::arr(items, |item| {
        Json::Obj(vec![
            ("name", Json::str(item.name.clone())),
            ("bytes", Json::UInt(item.bytes)),
        ])
    })
}

impl RecoverySummary {
    fn json(&self) -> Json {
        Json::Obj(vec![
            ("home", Json::str(self.home.clone())),
            ("epoch", Json::UInt(u64::from(self.epoch))),
            ("recovery_cut", Json::UInt(self.recovery_cut)),
            ("checkpoint_lsn", Json::UInt(self.checkpoint_lsn)),
            (
                "records_after_checkpoint",
                Json::usize(self.records_after_checkpoint),
            ),
            ("segments_scanned", Json::usize(self.segments_scanned)),
            ("frames_scanned", Json::usize(self.frames_scanned)),
            (
                "truncated_tail_bytes",
                Json::UInt(self.truncated_tail_bytes),
            ),
        ])
    }
}

impl BlobCensus {
    fn tree(&self) -> Json {
        Json::Obj(vec![
            ("blobs", artifacts(&self.blobs)),
            ("logical_bytes", Json::UInt(self.logical_bytes)),
            ("chunks", Json::UInt(self.chunks)),
            ("chunk_bytes", Json::UInt(self.chunk_bytes)),
            ("dedup_saved_bytes", Json::UInt(self.dedup_saved_bytes)),
            ("segments", Json::UInt(self.segments)),
            ("segment_bytes", Json::UInt(self.segment_bytes)),
            ("dead_bytes", Json::UInt(self.dead_bytes)),
            ("orphan_chunks", Json::UInt(self.orphan_chunks)),
            ("orphan_bytes", Json::UInt(self.orphan_bytes)),
            (
                "staged_leases",
                Json::arr(&self.staged_leases, |lease| Json::UInt(*lease)),
            ),
            ("quarantined", Json::UInt(self.quarantined)),
        ])
    }
}

/// Gives each report its two renderings: compact JSON and indented text.
macro_rules! rendered {
    ($($report:ty),*) => {$(
        impl $report {
            /// The report as compact JSON, as `--json` prints it.
            pub fn to_json(&self) -> String {
                self.tree().to_string()
            }

            /// The report as indented `key: value` text.
            pub fn to_text(&self) -> String {
                self.tree().to_text()
            }
        }
    )*};
}

rendered!(
    StoreInspection,
    BlobCensus,
    VerifyReport,
    RecoveryDryRun,
    ScrubRun
);

impl StoreInspection {
    fn tree(&self) -> Json {
        let cache = &self.cache;
        Json::Obj(vec![
            ("recovery", self.recovery.json()),
            ("manifest_bytes", Json::UInt(self.manifest_bytes)),
            ("wal_segments", artifacts(&self.wal_segments)),
            ("page_roots", Json::usize(self.page_roots)),
            ("pages", Json::usize(self.pages)),
            ("page_bytes", Json::UInt(self.page_bytes)),
            ("blobs", self.blobs.tree()),
            ("budget", budget_json(&self.budget)),
            ("cache_frames", Json::usize(cache.frames)),
            ("cache_resident_bytes", Json::UInt(cache.resident_bytes)),
        ])
    }
}

impl VerifyReport {
    fn tree(&self) -> Json {
        let check = |check: &Check| {
            Json::Obj(vec![
                ("name", Json::str(check.name)),
                (
                    "status",
                    Json::str(format!("{:?}", check.status).to_lowercase()),
                ),
                ("detail", Json::str(check.detail.clone())),
                ("failures", strings(&check.failures)),
            ])
        };
        Json::Obj(vec![
            ("passed", Json::Bool(self.passed())),
            (
                "recovery",
                Json::opt(self.recovery.as_ref(), RecoverySummary::json),
            ),
            ("checks", Json::arr(&self.checks, check)),
        ])
    }
}

impl RecoveryDryRun {
    fn tree(&self) -> Json {
        Json::Obj(vec![
            ("dry_run", Json::Bool(true)),
            ("recovery", self.recovery.json()),
            ("next_epoch", Json::UInt(u64::from(self.next_epoch))),
            (
                "epoch_advances",
                Json::Bool(self.next_epoch > self.recovery.epoch),
            ),
            ("directory_untouched", Json::Bool(self.directory_untouched)),
        ])
    }
}

impl ScrubRun {
    fn tree(&self) -> Json {
        let step = |step: &ScrubStep| {
            Json::Obj(vec![
                ("chunks_checked", Json::UInt(step.chunks_checked)),
                ("corrupt_chunks", strings(&step.corrupt_chunks)),
            ])
        };
        Json::Obj(vec![
            ("clean", Json::Bool(self.clean())),
            ("max_chunks_per_step", Json::usize(self.max_chunks_per_step)),
            ("steps", Json::arr(&self.steps, step)),
            ("pages_checked", Json::usize(self.pages_checked)),
            ("corrupt_chunks", strings(&self.corrupt_chunks)),
            ("corrupt_pages", strings(&self.corrupt_pages)),
        ])
    }
}
