//! What a sealed-page repack carries from selection to its root step, and
//! when it may vacate a generation without completing a Store checkpoint.
//!
//! Recovery replays the WAL from its basis's cutoff onto the basis root, so a
//! WAL member at or after that cutoff that wrote a frame of a vacated
//! generation would redo onto a page no root routes. Every WAL-bound frame
//! carries the LSN its member stamped, a generation file is written by one
//! member, and the recovery basis only advances. A generation whose named
//! pages all carry LSNs strictly below the WAL cutoff of a checkpoint this
//! runtime completed is therefore covered for good; any other generation waits
//! for a checkpoint first. No completed checkpoint is a horizon of zero, which
//! covers nothing.
//!
//! Selection's scan stands in for preparation's and planning's only under the
//! root basis (generation and tree identity) it was read under: a scan is a
//! pure function of that root and the generation file. Under another root,
//! preparation re-scans and planning refuses. `specs/lean/sealed_repack_bounds`
//! proves both rules and the one-checkpoint-per-pass bound.

use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::Mutex;

use worth_store_physical_format::DurablePhysicalRootManifest;

use super::sealed_page_scan::SealedGenerationScan;
use super::RecordPublicationDirector;
use crate::physical_runtime::{CompletedPhysicalCheckpoint, SealedGeneration};

#[cfg(test)]
#[path = "sealed_repack_source/tests.rs"]
mod tests;

/// The WAL end (exclusive) a completed checkpoint covered: no member below it
/// is replayed by recovery from that checkpoint or any later one.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(in crate::physical_runtime) struct RecoveryHorizon(u64);

impl RecoveryHorizon {
    /// Every frame stamped at or below `newest_page_lsn` precedes the horizon.
    pub(in crate::physical_runtime) const fn covers(self, newest_page_lsn: u64) -> bool {
        newest_page_lsn < self.0
    }
}

/// What repacking keeps across passes: where selection resumes, and the
/// newest horizon this runtime's maintenance checkpoints reached.
#[derive(Debug, Default)]
pub(super) struct SealedRepackProgress {
    pub(super) cursor: Mutex<Option<SealedGeneration>>,
    horizon: AtomicU64,
}

impl SealedRepackProgress {
    fn horizon(&self) -> RecoveryHorizon {
        RecoveryHorizon(self.horizon.load(Ordering::Acquire))
    }

    /// The recovery basis only advances, so an older horizon arriving late
    /// never replaces a newer one.
    fn advance(&self, covered_end_lsn_exclusive: u64) {
        self.horizon
            .fetch_max(covered_end_lsn_exclusive, Ordering::AcqRel);
    }
}

impl RecordPublicationDirector {
    pub(in crate::physical_runtime) fn sealed_repack_horizon(&self) -> RecoveryHorizon {
        self.sealed_repack.horizon()
    }

    /// Retains the horizon `completed` reached.
    pub(in crate::physical_runtime) fn note_maintenance_checkpoint(
        &self,
        completed: &CompletedPhysicalCheckpoint,
    ) {
        self.sealed_repack
            .advance(completed.basis().source().wal().covered_end_lsn_exclusive());
    }
}

/// The root basis a scan was read under.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
struct ScanRoot {
    generation: u64,
    tree_identity: u64,
}

impl ScanRoot {
    const fn of(root: &DurablePhysicalRootManifest) -> Self {
        Self {
            generation: root.generation(),
            tree_identity: root.tree_identity(),
        }
    }
}

/// One sealed generation's scan and the root basis it was read under.
pub(in crate::physical_runtime) struct SealedRepackSource {
    target: SealedGeneration,
    root: ScanRoot,
    scan: SealedGenerationScan,
}

impl SealedRepackSource {
    pub(super) const fn read(
        target: SealedGeneration,
        root: &DurablePhysicalRootManifest,
        scan: SealedGenerationScan,
    ) -> Self {
        Self {
            target,
            root: ScanRoot::of(root),
            scan,
        }
    }

    pub(in crate::physical_runtime) const fn target(&self) -> SealedGeneration {
        self.target
    }

    /// Whether this is exactly the scan `root` reads.
    pub(super) fn read_under(&self, root: &DurablePhysicalRootManifest) -> bool {
        self.root == ScanRoot::of(root)
    }

    /// Whether vacating this generation exposes no page recovery could redo.
    pub(in crate::physical_runtime) const fn covered_by(&self, horizon: RecoveryHorizon) -> bool {
        horizon.covers(self.scan.newest_page_lsn)
    }

    pub(in crate::physical_runtime::record_serving) const fn root_generation(&self) -> u64 {
        self.root.generation
    }

    pub(super) const fn scan(&self) -> &SealedGenerationScan {
        &self.scan
    }
}
