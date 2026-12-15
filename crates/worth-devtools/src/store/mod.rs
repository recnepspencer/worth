//! Offline inspection of one home's store directory, read-only: each
//! command opens the directory through `worth-store`'s own open sequence
//! on a copy-on-write overlay, so recovery, scrubbing and reclamation run
//! exactly as a reopen would run them, and the directory never changes.

mod overlay;
mod reports;

use std::collections::BTreeSet;
use std::path::{Path, PathBuf};
use std::sync::Arc;

use worth_query_host::HomeId;
use worth_store::{
    BlobId, Error as StoreError, Media, PageRef, ReclaimLimits, Recovery, Store, StoreConfig,
};

pub use reports::{
    Artifact, BlobCensus, Check, CheckStatus, RecoveryDryRun, RecoverySummary, ScrubRun, ScrubStep,
    StoreInspection, VerifyReport,
};

use crate::error::Error;
use overlay::{fingerprint, OverlayMedia};

/// The store's documented layout: its manifest and WAL segments. Blobs are
/// inspected only through the blob store's own census and listings.
const MANIFEST: &str = "manifest";
const WAL: &str = "wal";
/// The bytes of every blob chunk but a blob's last.
const CHUNK_BYTES: u64 = 64 * 1024;

/// One home's store directory, inspected without being changed.
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct StoreDirectory {
    path: PathBuf,
    home: Option<HomeId>,
}

/// A store opened on the overlay, with what its recovery found.
struct Opened {
    store: Store,
    recovery: Recovery,
    media: Arc<OverlayMedia>,
}

impl StoreDirectory {
    /// The store in `path`; its home is read from the manifest.
    pub fn new(path: impl AsRef<Path>) -> Self {
        Self {
            path: path.as_ref().to_owned(),
            home: None,
        }
    }

    /// Opens the store as `home`, refusing a directory of another home.
    pub fn with_home(mut self, home: HomeId) -> Self {
        self.home = Some(home);
        self
    }

    /// The manifest's recovery facts, WAL segments, pages, blobs and budget.
    pub fn inspect(&self) -> Result<StoreInspection, Error> {
        let opened = self.open()?;
        let (roots, pages, page_bytes, _) = walk_pages(&opened);
        let media = opened.media.as_ref();
        let mut wal_segments = Vec::new();
        for name in media.list(WAL)? {
            let name = format!("{WAL}/{name}");
            let bytes = media.stat(&name)?.unwrap_or(0);
            wal_segments.push(Artifact { name, bytes });
        }
        Ok(StoreInspection {
            recovery: summary(&opened),
            manifest_bytes: media.stat(MANIFEST)?.unwrap_or(0),
            wal_segments,
            page_roots: roots,
            pages,
            page_bytes,
            blobs: blob_census(&opened)?,
            budget: opened.store.pages().cache_pool().envelope(),
            cache: opened.store.pages().cache_pool().stats(),
        })
    }

    /// Committed blobs, staging leases, chunk dedup, orphans and quarantine.
    pub fn blobs(&self) -> Result<BlobCensus, Error> {
        blob_census(&self.open()?)
    }

    /// Checks the manifest, the WAL's frame checksums, that every page the
    /// checkpoint reaches reads back checksum-clean, and every blob chunk's
    /// hash. A manifest that does not open fails the report, not the call;
    /// a directory a live writer holds refuses the call.
    pub fn verify(&self) -> Result<VerifyReport, Error> {
        let opened = match self.open() {
            Ok(opened) => opened,
            Err(Error::Store(error)) if *error != StoreError::WriterLocked => {
                let check = failing(
                    "manifest",
                    "the store does not open",
                    vec![format!("{error:?}")],
                );
                return Ok(VerifyReport {
                    recovery: None,
                    checks: vec![check],
                });
            }
            Err(other) => return Err(other),
        };
        let report = summary(&opened);
        let mut checks = vec![Check {
            name: "manifest",
            status: CheckStatus::Pass,
            detail: format!(
                "checksum-valid manifest of home {} at epoch {}",
                report.home, report.epoch
            ),
            failures: Vec::new(),
        }];
        checks.push(match report.truncated_tail_bytes {
            0 => passing("wal", format!("{} frames in {} segments verify", report.frames_scanned, report.segments_scanned)),
            torn => Check {
                name: "wal",
                status: CheckStatus::Warn,
                detail: format!("{torn} bytes past the last valid frame; a crash leaves them and recovery cuts them"),
                failures: Vec::new(),
            },
        });
        let (_, pages, _, broken) = walk_pages(&opened);
        checks.push(match broken.is_empty() {
            true => passing("pages", format!("{pages} reachable pages verify")),
            false => failing("pages", "reachable pages fail their checksum", broken),
        });
        // The scrub names and quarantines rotten chunks. Verifying each blob
        // is read-only and also catches a record whose chunks no longer make
        // up the blob it names.
        let scrub = scrub_pass(&opened, usize::MAX)?;
        let mut corrupt: Vec<String> = (scrub.corrupt_chunks.iter())
            .map(|chunk| format!("chunk {chunk}"))
            .collect();
        // A rotten object record is a failure to report, not an error that
        // ends the check.
        for blob in opened.store.blobs().blob_ids() {
            if !opened.store.blobs().verify(blob).unwrap_or(false) {
                corrupt.push(format!("blob {blob}"));
            }
        }
        checks.push(match corrupt.is_empty() {
            true => passing(
                "blobs",
                format!("{} chunks hash to their names", scrub.chunks_checked()),
            ),
            false => failing(
                "blobs",
                "blob chunks no longer hash to their names",
                corrupt,
            ),
        });
        Ok(VerifyReport {
            recovery: Some(report),
            checks,
        })
    }

    /// What a reopen's recovery would do — commits replayed, tail bytes cut,
    /// the epoch reserved — and proof the directory did not change.
    pub fn recover_dry_run(&self) -> Result<RecoveryDryRun, Error> {
        let read = |error: std::io::Error| Error::Io {
            path: self.path.display().to_string(),
            detail: error.to_string(),
        };
        let before = fingerprint(&self.path).map_err(read)?;
        let opened = self.open()?;
        let recovery = summary(&opened);
        let next_epoch = opened.store.epoch().get();
        drop(opened);
        let after = fingerprint(&self.path).map_err(read)?;
        Ok(RecoveryDryRun {
            recovery,
            next_epoch,
            directory_untouched: before == after,
        })
    }

    /// Re-hashes every blob chunk in steps of at most `max_bytes_per_step`
    /// (whole chunks, at least one per step) and re-reads every reachable
    /// page, reporting each corrupt one.
    pub fn scrub(&self, max_bytes_per_step: u64) -> Result<ScrubRun, Error> {
        let opened = self.open()?;
        let chunks = usize::try_from(max_bytes_per_step / CHUNK_BYTES)
            .unwrap_or(usize::MAX)
            .max(1);
        let mut run = scrub_pass(&opened, chunks)?;
        let (_, pages, _, broken) = walk_pages(&opened);
        run.pages_checked = pages;
        run.corrupt_pages = broken;
        Ok(run)
    }

    fn open(&self) -> Result<Opened, Error> {
        if !self.path.is_dir() {
            return Err(Error::NotAStore {
                path: self.path.display().to_string(),
            });
        }
        let media = Arc::new(OverlayMedia::new(&self.path));
        if media.stat(MANIFEST)?.is_none() {
            return Err(Error::NotAStore {
                path: self.path.display().to_string(),
            });
        }
        let shared: Arc<dyn Media> = media.clone();
        let probe = self.home.unwrap_or(HomeId::from_bytes([0; 16]));
        let (store, recovery) = match Store::open_shared(shared.clone(), StoreConfig::new(probe)) {
            // The manifest names its home; a probe of another is refused
            // before recovery changes anything.
            Err(StoreError::ForeignHome { found, .. }) if self.home.is_none() => {
                Store::open_shared(shared, StoreConfig::new(found))?
            }
            opened => opened?,
        };
        Ok(Opened {
            store,
            recovery,
            media,
        })
    }
}

fn passing(name: &'static str, detail: String) -> Check {
    Check {
        name,
        status: CheckStatus::Pass,
        detail,
        failures: Vec::new(),
    }
}

fn failing(name: &'static str, detail: &str, failures: Vec<String>) -> Check {
    Check {
        name,
        status: CheckStatus::Fail,
        detail: detail.to_owned(),
        failures,
    }
}

fn summary(opened: &Opened) -> RecoverySummary {
    let report = opened.recovery.report();
    RecoverySummary {
        home: opened.store.home().to_string(),
        epoch: report.epoch.get().saturating_sub(1),
        recovery_cut: report.recovery_cut.get(),
        checkpoint_lsn: report.checkpoint_lsn.get(),
        records_after_checkpoint: opened.recovery.records().len(),
        segments_scanned: report.segments_scanned,
        frames_scanned: report.frames_scanned,
        truncated_tail_bytes: report.truncated_bytes,
    }
}

/// Root count, reachable page count and bytes, and every page that fails
/// to read back, walking the checkpoint's roots once each.
fn walk_pages(opened: &Opened) -> (usize, usize, u64, Vec<String>) {
    let pages = opened.store.pages();
    let roots = opened.recovery.roots();
    let mut seen: BTreeSet<PageRef> = BTreeSet::new();
    let (mut bytes, mut broken) = (0u64, Vec::new());
    let mut pending: Vec<PageRef> = roots.to_vec();
    while let Some(page) = pending.pop() {
        if !seen.insert(page) {
            continue;
        }
        let name = format!("page {}@{}", page.slot(), page.generation());
        match pages.read(page) {
            Ok(read) => bytes += u64::try_from(read.len()).unwrap_or(0),
            Err(error) => broken.push(format!("{name}: {error:?}")),
        }
        match pages.children(page) {
            Ok(children) => pending.extend(children),
            Err(error) => broken.push(format!("{name} children: {error:?}")),
        }
    }
    (roots.len(), seen.len(), bytes, broken)
}

/// Every committed blob and its length.
fn objects(opened: &Opened) -> Result<Vec<(BlobId, u64)>, Error> {
    let blobs = opened.store.blobs();
    let mut found = Vec::new();
    for blob in blobs.blob_ids() {
        found.push((blob, blobs.reader(blob)?.len()));
    }
    Ok(found)
}

fn blob_census(opened: &Opened) -> Result<BlobCensus, Error> {
    let blobs = objects(opened)?;
    let inventory = opened.store.blobs().inventory()?;
    let logical_bytes = blobs.iter().map(|(_, bytes)| bytes).sum::<u64>();
    let staged_leases = (opened.store.blobs().staged_leases().into_iter())
        .map(|lease| lease.get())
        .collect();
    // Collect on the overlay with every committed blob live: what it
    // removes is exactly what nothing references.
    let live: Vec<BlobId> = blobs.iter().map(|(blob, _)| *blob).collect();
    let orphans = opened
        .store
        .blobs()
        .reclaim_within_budget(&live, ReclaimLimits::UNBOUNDED)?;
    Ok(BlobCensus {
        blobs: (blobs.iter())
            .map(|(blob, bytes)| Artifact {
                name: blob.to_string(),
                bytes: *bytes,
            })
            .collect(),
        logical_bytes,
        chunks: inventory.chunks,
        chunk_bytes: inventory.chunk_bytes,
        dedup_saved_bytes: logical_bytes.saturating_sub(inventory.chunk_bytes),
        segments: inventory.segments,
        segment_bytes: inventory.segment_bytes,
        dead_bytes: inventory.dead_bytes,
        orphan_chunks: orphans.chunks_removed,
        orphan_bytes: orphans.bytes_removed,
        staged_leases,
        quarantined: inventory.quarantined,
    })
}

/// One full incremental scrub pass in steps of `max_chunks`.
fn scrub_pass(opened: &Opened, max_chunks: usize) -> Result<ScrubRun, Error> {
    let mut run = ScrubRun {
        max_chunks_per_step: max_chunks,
        ..ScrubRun::default()
    };
    // Each step advances past at least one chunk, so a pass ends within
    // one step per chunk.
    let chunks = opened.store.blobs().inventory()?.chunks;
    let bound = usize::try_from(chunks)
        .unwrap_or(usize::MAX)
        .saturating_add(1);
    for _ in 0..bound {
        let step = opened.store.blobs().scrub_step(max_chunks)?;
        run.corrupt_chunks
            .extend(step.corrupt_chunks.iter().cloned());
        run.steps.push(ScrubStep {
            chunks_checked: step.chunks_checked,
            corrupt_chunks: step.corrupt_chunks,
        });
        if step.completed_pass {
            break;
        }
    }
    Ok(run)
}

impl ScrubRun {
    fn chunks_checked(&self) -> u64 {
        self.steps.iter().map(|step| step.chunks_checked).sum()
    }
}
